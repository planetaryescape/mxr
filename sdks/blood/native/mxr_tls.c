#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <time.h>
#include <errno.h>

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define SECURITY_WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <security.h>
#include <schannel.h>
#include <bcrypt.h>
#elif defined(__APPLE__)
#include <pthread.h>
#include <Network/Network.h>
#include <dispatch/dispatch.h>
#include <CommonCrypto/CommonDigest.h>
#include <sys/time.h>
#else
#include <pthread.h>
#include <sys/types.h>
#include <sys/socket.h>
#include <netdb.h>
#include <fcntl.h>
#include <poll.h>
#include <unistd.h>
#include <openssl/ssl.h>
#include <openssl/err.h>
#include <openssl/evp.h>
#include <openssl/rand.h>
#include <openssl/x509v3.h>
#endif

#define MXR_TLS_MAX_CONNS 128

#ifdef _WIN32
static SRWLOCK g_table_mu = SRWLOCK_INIT;
#else
static pthread_mutex_t g_table_mu = PTHREAD_MUTEX_INITIALIZER;
#endif

static int mxr_copy_host(const uint8_t *host_ptr, size_t host_len, char *out, size_t out_cap) {
    if (!host_ptr || host_len == 0 || host_len >= out_cap) {
        return -1;
    }
    for (size_t i = 0; i < host_len; i++) {
        if (host_ptr[i] == 0) {
            return -1;
        }
    }
    memcpy(out, host_ptr, host_len);
    out[host_len] = '\0';
    return 0;
}

#ifdef _WIN32

typedef struct {
    SOCKET sock;
    CredHandle cred;
    int has_cred;
    CtxtHandle ctx;
    int has_ctx;
    SecPkgContext_StreamSizes sizes;
    uint8_t *enc_buf;
    size_t enc_len;
    size_t enc_cap;
    uint8_t *dec_buf;
    size_t dec_off;
    size_t dec_len;
    size_t dec_cap;
    int eof;
} MxrTlsConn;

static MxrTlsConn *g_conns[MXR_TLS_MAX_CONNS];
static INIT_ONCE g_wsa_once = INIT_ONCE_STATIC_INIT;

static BOOL CALLBACK mxr_wsa_init_cb(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once;
    (void)param;
    (void)ctx;
    WSADATA wsa;
    return WSAStartup(MAKEWORD(2, 2), &wsa) == 0;
}

static int mxr_wsa_ensure(void) {
    return InitOnceExecuteOnce(&g_wsa_once, mxr_wsa_init_cb, NULL, NULL) ? 0 : -1;
}

static uint64_t mxr_now_ms(void) {
    return (uint64_t)GetTickCount64();
}

static int mxr_win_poll_sock(SOCKET s, SHORT events, uint64_t deadline_ms, int has_deadline) {
    for (;;) {
        int wait_ms = -1;
        if (has_deadline) {
            uint64_t now = mxr_now_ms();
            if (now >= deadline_ms) {
                return 0;
            }
            uint64_t rem = deadline_ms - now;
            wait_ms = rem > 2147483647ULL ? 2147483647 : (int)rem;
        }
        WSAPOLLFD pfd;
        pfd.fd = s;
        pfd.events = events;
        pfd.revents = 0;
        int rc = WSAPoll(&pfd, 1, wait_ms);
        if (rc == SOCKET_ERROR) {
            if (WSAGetLastError() == WSAEINTR) {
                continue;
            }
            return -1;
        }
        if (rc > 0 && (pfd.revents & POLLNVAL)) {
            return -1;
        }
        return rc;
    }
}

static int mxr_win_send_raw(SOCKET s, const uint8_t *buf, size_t len, uint64_t deadline_ms, int has_deadline) {
    size_t sent = 0;
    while (sent < len) {
        size_t chunk = len - sent;
        if (chunk > 65536ULL) {
            chunk = 65536ULL;
        }
        int rc = send(s, (const char *)(buf + sent), (int)chunk, 0);
        if (rc > 0) {
            sent += (size_t)rc;
            continue;
        }
        if (rc == SOCKET_ERROR && WSAGetLastError() == WSAEWOULDBLOCK) {
            int pr = mxr_win_poll_sock(s, POLLWRNORM, deadline_ms, has_deadline);
            if (pr > 0) {
                continue;
            }
            return pr == 0 ? -2 : -1;
        }
        return -1;
    }
    return 0;
}

static int mxr_win_ensure_cap(uint8_t **buf, size_t *cap, size_t need) {
    if (need <= *cap) {
        return 0;
    }
    size_t next_cap = *cap == 0 ? 16384 : *cap;
    while (next_cap < need) {
        next_cap *= 2;
    }
    uint8_t *next = (uint8_t *)realloc(*buf, next_cap);
    if (!next) {
        return -1;
    }
    *buf = next;
    *cap = next_cap;
    return 0;
}

static int mxr_win_recv_enc(MxrTlsConn *c, uint64_t deadline_ms, int has_deadline) {
    if (mxr_win_ensure_cap(&c->enc_buf, &c->enc_cap, c->enc_len + 16384) != 0) {
        return -1;
    }
    for (;;) {
        int rc = recv(c->sock, (char *)(c->enc_buf + c->enc_len), (int)(c->enc_cap - c->enc_len), 0);
        if (rc > 0) {
            c->enc_len += (size_t)rc;
            return 1;
        }
        if (rc == 0) {
            return 0;
        }
        if (WSAGetLastError() == WSAEWOULDBLOCK) {
            int pr = mxr_win_poll_sock(c->sock, POLLRDNORM, deadline_ms, has_deadline);
            if (pr > 0) {
                continue;
            }
            return pr == 0 ? -2 : -1;
        }
        return -1;
    }
}

static int mxr_win_handshake(MxrTlsConn *c, const char *host, uint64_t deadline_ms, int has_deadline, int initial) {
    DWORD flags = ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_CONFIDENTIALITY |
                  ISC_REQ_EXTENDED_ERROR | ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_STREAM |
                  ISC_REQ_USE_SUPPLIED_CREDS;
    int first = initial;
    for (;;) {
        SecBuffer in_bufs[2];
        SecBufferDesc in_desc;
        SecBufferDesc *in_desc_ptr = NULL;
        if (!first) {
            in_bufs[0].pvBuffer = c->enc_buf;
            in_bufs[0].cbBuffer = (unsigned long)c->enc_len;
            in_bufs[0].BufferType = SECBUFFER_TOKEN;
            in_bufs[1].pvBuffer = NULL;
            in_bufs[1].cbBuffer = 0;
            in_bufs[1].BufferType = SECBUFFER_EMPTY;
            in_desc.ulVersion = SECBUFFER_VERSION;
            in_desc.cBuffers = 2;
            in_desc.pBuffers = in_bufs;
            in_desc_ptr = &in_desc;
        }

        SecBuffer out_bufs[1];
        out_bufs[0].pvBuffer = NULL;
        out_bufs[0].cbBuffer = 0;
        out_bufs[0].BufferType = SECBUFFER_TOKEN;
        SecBufferDesc out_desc;
        out_desc.ulVersion = SECBUFFER_VERSION;
        out_desc.cBuffers = 1;
        out_desc.pBuffers = out_bufs;

        DWORD out_flags = 0;
        SECURITY_STATUS st = InitializeSecurityContextA(
            &c->cred,
            first ? NULL : &c->ctx,
            (SEC_CHAR *)host,
            flags,
            0,
            0,
            in_desc_ptr,
            0,
            first ? &c->ctx : NULL,
            &out_desc,
            &out_flags,
            NULL
        );

        if (first && (st == SEC_I_CONTINUE_NEEDED || st == SEC_E_OK)) {
            c->has_ctx = 1;
            first = 0;
        }

        if (out_bufs[0].cbBuffer > 0 && out_bufs[0].pvBuffer != NULL) {
            int sr = mxr_win_send_raw(c->sock, (const uint8_t *)out_bufs[0].pvBuffer, out_bufs[0].cbBuffer, deadline_ms, has_deadline);
            FreeContextBuffer(out_bufs[0].pvBuffer);
            if (sr != 0) {
                return sr;
            }
        } else if (out_bufs[0].pvBuffer != NULL) {
            FreeContextBuffer(out_bufs[0].pvBuffer);
        }

        if (st == SEC_E_INCOMPLETE_MESSAGE) {
            int rr = mxr_win_recv_enc(c, deadline_ms, has_deadline);
            if (rr <= 0) {
                return rr == -2 ? -2 : -1;
            }
            continue;
        }

        if (in_desc_ptr != NULL) {
            if (in_bufs[1].BufferType == SECBUFFER_EXTRA && in_bufs[1].cbBuffer > 0) {
                size_t extra = in_bufs[1].cbBuffer;
                memmove(c->enc_buf, c->enc_buf + (c->enc_len - extra), extra);
                c->enc_len = extra;
            } else {
                c->enc_len = 0;
            }
        }

        if (st == SEC_E_OK) {
            if (QueryContextAttributesA(&c->ctx, SECPKG_ATTR_STREAM_SIZES, &c->sizes) != SEC_E_OK) {
                return -1;
            }
            return 0;
        }

        if (st == SEC_I_CONTINUE_NEEDED) {
            if (c->enc_len == 0) {
                int rr = mxr_win_recv_enc(c, deadline_ms, has_deadline);
                if (rr <= 0) {
                    return rr == -2 ? -2 : -1;
                }
            }
            continue;
        }

        if (st == SEC_I_INCOMPLETE_CREDENTIALS) {
            continue;
        }

        return -1;
    }
}

static MxrTlsConn *mxr_lookup_conn(int64_t handle) {
    if (handle <= 0 || handle > MXR_TLS_MAX_CONNS) {
        return NULL;
    }
    AcquireSRWLockExclusive(&g_table_mu);
    MxrTlsConn *c = g_conns[handle - 1];
    ReleaseSRWLockExclusive(&g_table_mu);
    return c;
}

static void mxr_win_free_conn(MxrTlsConn *c) {
    if (!c) {
        return;
    }
    if (c->has_ctx) {
        DeleteSecurityContext(&c->ctx);
    }
    if (c->has_cred) {
        FreeCredentialsHandle(&c->cred);
    }
    if (c->sock != INVALID_SOCKET) {
        closesocket(c->sock);
    }
    free(c->enc_buf);
    free(c->dec_buf);
    free(c);
}

int64_t mxr_tls_connect(const uint8_t *host_ptr, size_t host_len, uint16_t port, uint64_t timeout_ms) {
    if (mxr_wsa_ensure() != 0) {
        return -1;
    }
    char host[256];
    if (mxr_copy_host(host_ptr, host_len, host, sizeof(host)) != 0 || port == 0) {
        return -1;
    }
    char port_buf[16];
    snprintf(port_buf, sizeof(port_buf), "%u", (unsigned)port);

    struct addrinfo hints;
    memset(&hints, 0, sizeof(hints));
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_family = AF_UNSPEC;

    struct addrinfo *res = NULL;
    if (getaddrinfo(host, port_buf, &hints, &res) != 0 || !res) {
        return -1;
    }

    int has_deadline = timeout_ms > 0;
    uint64_t deadline = has_deadline ? mxr_now_ms() + timeout_ms : 0;
    SOCKET sock = INVALID_SOCKET;
    int timed_out = 0;

    for (struct addrinfo *it = res; it != NULL; it = it->ai_next) {
        SOCKET s = socket(it->ai_family, it->ai_socktype, it->ai_protocol);
        if (s == INVALID_SOCKET) {
            continue;
        }
        u_long nb = 1;
        if (ioctlsocket(s, FIONBIO, &nb) != 0) {
            closesocket(s);
            continue;
        }
        int rc = connect(s, it->ai_addr, (int)it->ai_addrlen);
        if (rc == 0) {
            sock = s;
            break;
        }
        if (WSAGetLastError() == WSAEWOULDBLOCK) {
            int pr = mxr_win_poll_sock(s, POLLWRNORM, deadline, has_deadline);
            if (pr > 0) {
                int so_err = 0;
                int so_len = (int)sizeof(so_err);
                if (getsockopt(s, SOL_SOCKET, SO_ERROR, (char *)&so_err, &so_len) == 0 && so_err == 0) {
                    sock = s;
                    break;
                }
            } else if (pr == 0) {
                timed_out = 1;
            }
        }
        closesocket(s);
        if (timed_out) {
            break;
        }
    }
    freeaddrinfo(res);

    if (sock == INVALID_SOCKET) {
        return timed_out ? -2 : -1;
    }

    MxrTlsConn *c = (MxrTlsConn *)calloc(1, sizeof(MxrTlsConn));
    if (!c) {
        closesocket(sock);
        return -1;
    }
    c->sock = sock;

    SCHANNEL_CRED sc;
    memset(&sc, 0, sizeof(sc));
    sc.dwVersion = SCHANNEL_CRED_VERSION;
    sc.dwFlags = SCH_CRED_NO_DEFAULT_CREDS | SCH_CRED_AUTO_CRED_VALIDATION | SCH_USE_STRONG_CRYPTO;

    if (AcquireCredentialsHandleA(NULL, UNISP_NAME_A, SECPKG_CRED_OUTBOUND, NULL, &sc, NULL, NULL, &c->cred, NULL) != SEC_E_OK) {
        mxr_win_free_conn(c);
        return -1;
    }
    c->has_cred = 1;

    int hr = mxr_win_handshake(c, host, deadline, has_deadline, 1);
    if (hr != 0) {
        mxr_win_free_conn(c);
        return hr == -2 ? -2 : -1;
    }

    int64_t slot = -1;
    AcquireSRWLockExclusive(&g_table_mu);
    for (int i = 0; i < MXR_TLS_MAX_CONNS; i++) {
        if (!g_conns[i]) {
            g_conns[i] = c;
            slot = (int64_t)(i + 1);
            break;
        }
    }
    ReleaseSRWLockExclusive(&g_table_mu);

    if (slot < 0) {
        mxr_win_free_conn(c);
        return -1;
    }
    return slot;
}

int32_t mxr_tls_write_all(int64_t handle, const uint8_t *buf, size_t len, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c || (!buf && len > 0)) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    int has_deadline = timeout_ms > 0;
    uint64_t deadline = has_deadline ? mxr_now_ms() + timeout_ms : 0;
    size_t max_msg = c->sizes.cbMaximumMessage > 0 ? c->sizes.cbMaximumMessage : 16384;
    size_t frame_cap = (size_t)c->sizes.cbHeader + max_msg + (size_t)c->sizes.cbTrailer;
    uint8_t *frame = (uint8_t *)malloc(frame_cap);
    if (!frame) {
        return -1;
    }

    size_t sent = 0;
    while (sent < len) {
        size_t chunk = len - sent;
        if (chunk > max_msg) {
            chunk = max_msg;
        }
        memcpy(frame + c->sizes.cbHeader, buf + sent, chunk);

        SecBuffer bufs[4];
        bufs[0].pvBuffer = frame;
        bufs[0].cbBuffer = c->sizes.cbHeader;
        bufs[0].BufferType = SECBUFFER_STREAM_HEADER;
        bufs[1].pvBuffer = frame + c->sizes.cbHeader;
        bufs[1].cbBuffer = (unsigned long)chunk;
        bufs[1].BufferType = SECBUFFER_DATA;
        bufs[2].pvBuffer = frame + c->sizes.cbHeader + chunk;
        bufs[2].cbBuffer = c->sizes.cbTrailer;
        bufs[2].BufferType = SECBUFFER_STREAM_TRAILER;
        bufs[3].pvBuffer = NULL;
        bufs[3].cbBuffer = 0;
        bufs[3].BufferType = SECBUFFER_EMPTY;

        SecBufferDesc desc;
        desc.ulVersion = SECBUFFER_VERSION;
        desc.cBuffers = 4;
        desc.pBuffers = bufs;

        if (EncryptMessage(&c->ctx, 0, &desc, 0) != SEC_E_OK) {
            free(frame);
            return -1;
        }
        size_t total = (size_t)bufs[0].cbBuffer + (size_t)bufs[1].cbBuffer + (size_t)bufs[2].cbBuffer;
        int sr = mxr_win_send_raw(c->sock, frame, total, deadline, has_deadline);
        if (sr != 0) {
            free(frame);
            return sr;
        }
        sent += chunk;
    }
    free(frame);
    return 0;
}

int32_t mxr_tls_poll_read(int64_t handle, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c) {
        return -1;
    }
    if (c->dec_len > c->dec_off || c->enc_len > 0 || c->eof) {
        return 1;
    }
    if (timeout_ms == 0) {
        for (;;) {
            WSAPOLLFD pfd;
            pfd.fd = c->sock;
            pfd.events = POLLRDNORM;
            pfd.revents = 0;
            int rc = WSAPoll(&pfd, 1, 0);
            if (rc == SOCKET_ERROR) {
                if (WSAGetLastError() == WSAEINTR) {
                    continue;
                }
                return -1;
            }
            if (rc > 0 && (pfd.revents & POLLNVAL)) {
                return -1;
            }
            return rc > 0 ? 1 : 0;
        }
    }
    uint64_t deadline = mxr_now_ms() + timeout_ms;
    int pr = mxr_win_poll_sock(c->sock, POLLRDNORM, deadline, 1);
    if (pr > 0) {
        return 1;
    }
    return pr == 0 ? 0 : -1;
}

int64_t mxr_tls_read(int64_t handle, uint8_t *buf, size_t len, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c || !buf) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    if (c->dec_len > c->dec_off) {
        size_t avail = c->dec_len - c->dec_off;
        size_t take = avail < len ? avail : len;
        memcpy(buf, c->dec_buf + c->dec_off, take);
        c->dec_off += take;
        if (c->dec_off == c->dec_len) {
            c->dec_off = 0;
            c->dec_len = 0;
        }
        return (int64_t)take;
    }
    if (c->eof) {
        return 0;
    }

    int has_deadline = timeout_ms > 0;
    uint64_t deadline = has_deadline ? mxr_now_ms() + timeout_ms : 0;

    for (;;) {
        if (c->enc_len == 0) {
            int rr = mxr_win_recv_enc(c, deadline, has_deadline);
            if (rr == 0) {
                c->eof = 1;
                return 0;
            }
            if (rr < 0) {
                return rr == -2 ? -2 : -1;
            }
        }

        SecBuffer bufs[4];
        bufs[0].pvBuffer = c->enc_buf;
        bufs[0].cbBuffer = (unsigned long)c->enc_len;
        bufs[0].BufferType = SECBUFFER_DATA;
        bufs[1].pvBuffer = NULL;
        bufs[1].cbBuffer = 0;
        bufs[1].BufferType = SECBUFFER_EMPTY;
        bufs[2].pvBuffer = NULL;
        bufs[2].cbBuffer = 0;
        bufs[2].BufferType = SECBUFFER_EMPTY;
        bufs[3].pvBuffer = NULL;
        bufs[3].cbBuffer = 0;
        bufs[3].BufferType = SECBUFFER_EMPTY;

        SecBufferDesc desc;
        desc.ulVersion = SECBUFFER_VERSION;
        desc.cBuffers = 4;
        desc.pBuffers = bufs;

        SECURITY_STATUS st = DecryptMessage(&c->ctx, &desc, 0, NULL);
        if (st == SEC_E_INCOMPLETE_MESSAGE) {
            int rr = mxr_win_recv_enc(c, deadline, has_deadline);
            if (rr == 0) {
                c->eof = 1;
                return 0;
            }
            if (rr < 0) {
                return rr == -2 ? -2 : -1;
            }
            continue;
        }

        SecBuffer *data_buf = NULL;
        SecBuffer *extra_buf = NULL;
        for (int i = 0; i < 4; i++) {
            if (!data_buf && bufs[i].BufferType == SECBUFFER_DATA) {
                data_buf = &bufs[i];
            } else if (!extra_buf && bufs[i].BufferType == SECBUFFER_EXTRA) {
                extra_buf = &bufs[i];
            }
        }

        if (st == SEC_I_CONTEXT_EXPIRED) {
            c->enc_len = 0;
            c->eof = 1;
            return 0;
        }

        if (st != SEC_E_OK && st != SEC_I_RENEGOTIATE) {
            return -1;
        }

        size_t data_len = data_buf ? data_buf->cbBuffer : 0;
        uint8_t *data_ptr = data_buf ? (uint8_t *)data_buf->pvBuffer : NULL;
        size_t extra_len = extra_buf ? extra_buf->cbBuffer : 0;
        uint8_t *extra_ptr = extra_buf ? (uint8_t *)extra_buf->pvBuffer : NULL;

        size_t take = 0;
        if (data_len > 0) {
            take = data_len < len ? data_len : len;
            memcpy(buf, data_ptr, take);
            size_t rem = data_len - take;
            if (rem > 0) {
                if (mxr_win_ensure_cap(&c->dec_buf, &c->dec_cap, rem) != 0) {
                    return -1;
                }
                memcpy(c->dec_buf, data_ptr + take, rem);
                c->dec_off = 0;
                c->dec_len = rem;
            }
        }

        if (extra_len > 0 && extra_ptr != NULL) {
            memmove(c->enc_buf, extra_ptr, extra_len);
            c->enc_len = extra_len;
        } else {
            c->enc_len = 0;
        }

        if (st == SEC_I_RENEGOTIATE) {
            int hr = mxr_win_handshake(c, "", deadline, has_deadline, 0);
            if (hr != 0) {
                return hr == -2 ? -2 : -1;
            }
        }

        if (take > 0) {
            return (int64_t)take;
        }
    }
}

void mxr_tls_close(int64_t handle) {
    if (handle <= 0 || handle > MXR_TLS_MAX_CONNS) {
        return;
    }
    AcquireSRWLockExclusive(&g_table_mu);
    MxrTlsConn *c = g_conns[handle - 1];
    g_conns[handle - 1] = NULL;
    ReleaseSRWLockExclusive(&g_table_mu);
    if (!c) {
        return;
    }
    if (c->has_ctx) {
        DWORD shutdown_type = SCHANNEL_SHUTDOWN;
        SecBuffer sbuf;
        sbuf.pvBuffer = &shutdown_type;
        sbuf.cbBuffer = sizeof(shutdown_type);
        sbuf.BufferType = SECBUFFER_TOKEN;
        SecBufferDesc sdesc;
        sdesc.ulVersion = SECBUFFER_VERSION;
        sdesc.cBuffers = 1;
        sdesc.pBuffers = &sbuf;
        if (ApplyControlToken(&c->ctx, &sdesc) == SEC_E_OK) {
            SecBuffer obuf;
            obuf.pvBuffer = NULL;
            obuf.cbBuffer = 0;
            obuf.BufferType = SECBUFFER_TOKEN;
            SecBufferDesc odesc;
            odesc.ulVersion = SECBUFFER_VERSION;
            odesc.cBuffers = 1;
            odesc.pBuffers = &obuf;
            DWORD flags = ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_CONFIDENTIALITY |
                          ISC_REQ_EXTENDED_ERROR | ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_STREAM;
            DWORD out_flags = 0;
            if (InitializeSecurityContextA(&c->cred, &c->ctx, NULL, flags, 0, 0, NULL, 0, &c->ctx, &odesc, &out_flags, NULL) == SEC_E_OK) {
                if (obuf.cbBuffer > 0 && obuf.pvBuffer != NULL) {
                    (void)mxr_win_send_raw(c->sock, (const uint8_t *)obuf.pvBuffer, obuf.cbBuffer, mxr_now_ms() + 1000ULL, 1);
                }
            }
            if (obuf.pvBuffer != NULL) {
                FreeContextBuffer(obuf.pvBuffer);
            }
        }
    }
    mxr_win_free_conn(c);
}

int32_t mxr_tls_sha1(const uint8_t *data, size_t len, uint8_t *out, size_t out_len) {
    if (!out || out_len < 20) {
        return -1;
    }
    BCRYPT_ALG_HANDLE alg = NULL;
    BCRYPT_HASH_HANDLE hash = NULL;
    int32_t res = -1;
    if (BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA1_ALGORITHM, NULL, 0) != 0) {
        return -1;
    }
    if (BCryptCreateHash(alg, &hash, NULL, 0, NULL, 0, 0) == 0) {
        if (len == 0 || BCryptHashData(hash, (PUCHAR)data, (ULONG)len, 0) == 0) {
            if (BCryptFinishHash(hash, out, 20, 0) == 0) {
                res = 0;
            }
        }
        BCryptDestroyHash(hash);
    }
    BCryptCloseAlgorithmProvider(alg, 0);
    return res;
}

int32_t mxr_tls_random(uint8_t *out, size_t len) {
    if (!out) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    return BCryptGenRandom(NULL, out, (ULONG)len, BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0 ? 0 : -1;
}

#elif defined(__APPLE__)

#define MXR_TLS_BUF_HIGH_WATER (256 * 1024)

typedef struct {
    int in_use;
    int closed;
    int eof;
    int failed;
    int receive_armed;
    int ready_state;
    dispatch_semaphore_t connect_sem;
    nw_connection_t conn;
    dispatch_queue_t queue;
    pthread_mutex_t mu;
    pthread_cond_t cond;
    uint8_t *buf;
    size_t len;
    size_t cap;
    size_t off;
} MxrTlsConn;

typedef struct {
    pthread_mutex_t mu;
    int done;
    int abandoned;
    int32_t status;
    dispatch_semaphore_t sem;
} MxrSendState;

static MxrTlsConn *g_conns[MXR_TLS_MAX_CONNS];

static void mxr_apple_arm_receive(MxrTlsConn *c);

static void mxr_apple_append(MxrTlsConn *c, const uint8_t *data, size_t n) {
    if (n == 0) {
        return;
    }
    if (c->off > 0 && c->off == c->len) {
        c->off = 0;
        c->len = 0;
    }
    if (c->off > 0 && c->len - c->off + n <= c->cap) {
        memmove(c->buf, c->buf + c->off, c->len - c->off);
        c->len -= c->off;
        c->off = 0;
    }
    if (c->len + n > c->cap) {
        size_t active = c->len - c->off;
        size_t need = active + n;
        size_t next_cap = c->cap == 0 ? 16384 : c->cap;
        while (next_cap < need) {
            next_cap *= 2;
        }
        uint8_t *next = (uint8_t *)malloc(next_cap);
        if (!next) {
            c->failed = 1;
            return;
        }
        if (active > 0) {
            memcpy(next, c->buf + c->off, active);
        }
        free(c->buf);
        c->buf = next;
        c->cap = next_cap;
        c->len = active;
        c->off = 0;
    }
    memcpy(c->buf + c->len, data, n);
    c->len += n;
}

static void mxr_apple_arm_receive(MxrTlsConn *c) {
    if (c->closed || c->eof || c->failed || c->receive_armed) {
        return;
    }
    if (c->len - c->off >= MXR_TLS_BUF_HIGH_WATER) {
        return;
    }
    c->receive_armed = 1;
    nw_connection_receive(c->conn, 1, 65536, ^(dispatch_data_t content, nw_content_context_t context, bool is_complete, nw_error_t error) {
        (void)context;
        pthread_mutex_lock(&c->mu);
        c->receive_armed = 0;
        if (content != NULL) {
            dispatch_data_apply(content, ^bool(dispatch_data_t region, size_t offset, const void *buffer, size_t size) {
                (void)region;
                (void)offset;
                mxr_apple_append(c, (const uint8_t *)buffer, size);
                return !c->failed;
            });
        }
        if (error != NULL) {
            c->failed = 1;
        }
        if (is_complete) {
            c->eof = 1;
        }
        if (!c->closed && !c->eof && !c->failed) {
            mxr_apple_arm_receive(c);
        }
        pthread_cond_broadcast(&c->cond);
        pthread_mutex_unlock(&c->mu);
    });
}

static int mxr_abs_timeout(struct timespec *out, uint64_t timeout_ms) {
    struct timeval tv;
    if (gettimeofday(&tv, NULL) != 0) {
        return -1;
    }
    uint64_t total_us = (uint64_t)tv.tv_usec + (timeout_ms % 1000) * 1000ULL;
    out->tv_sec = tv.tv_sec + (time_t)(timeout_ms / 1000) + (time_t)(total_us / 1000000ULL);
    out->tv_nsec = (long)((total_us % 1000000ULL) * 1000ULL);
    return 0;
}

static MxrTlsConn *mxr_lookup_conn(int64_t handle) {
    if (handle <= 0 || handle > MXR_TLS_MAX_CONNS) {
        return NULL;
    }
    pthread_mutex_lock(&g_table_mu);
    MxrTlsConn *c = g_conns[handle - 1];
    pthread_mutex_unlock(&g_table_mu);
    return c;
}

int64_t mxr_tls_connect(const uint8_t *host_ptr, size_t host_len, uint16_t port, uint64_t timeout_ms) {
    char host[256];
    if (mxr_copy_host(host_ptr, host_len, host, sizeof(host)) != 0 || port == 0) {
        return -1;
    }
    char port_buf[16];
    snprintf(port_buf, sizeof(port_buf), "%u", (unsigned)port);

    nw_endpoint_t endpoint = nw_endpoint_create_host(host, port_buf);
    if (!endpoint) {
        return -1;
    }
    nw_parameters_t params = nw_parameters_create_secure_tcp(
        NW_PARAMETERS_DEFAULT_CONFIGURATION,
        NW_PARAMETERS_DEFAULT_CONFIGURATION
    );
    if (!params) {
        nw_release(endpoint);
        return -1;
    }
    nw_connection_t conn = nw_connection_create(endpoint, params);
    nw_release(endpoint);
    nw_release(params);
    if (!conn) {
        return -1;
    }

    dispatch_queue_t queue = dispatch_queue_create("com.mxr.blood.tls", DISPATCH_QUEUE_SERIAL);
    if (!queue) {
        nw_release(conn);
        return -1;
    }

    MxrTlsConn *c = (MxrTlsConn *)calloc(1, sizeof(MxrTlsConn));
    if (!c) {
        dispatch_release(queue);
        nw_release(conn);
        return -1;
    }
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    if (!sem) {
        free(c);
        dispatch_release(queue);
        nw_release(conn);
        return -1;
    }
    c->in_use = 1;
    c->conn = conn;
    c->queue = queue;
    c->connect_sem = sem;
    pthread_mutex_init(&c->mu, NULL);
    pthread_cond_init(&c->cond, NULL);

    nw_connection_set_queue(conn, queue);
    nw_connection_set_state_changed_handler(conn, ^(nw_connection_state_t state, nw_error_t error) {
        (void)error;
        if (state == nw_connection_state_ready) {
            pthread_mutex_lock(&c->mu);
            if (c->ready_state == 0) {
                c->ready_state = 1;
                if (c->connect_sem != NULL) {
                    dispatch_semaphore_signal(c->connect_sem);
                    c->connect_sem = NULL;
                }
            }
            pthread_mutex_unlock(&c->mu);
        } else if (state == nw_connection_state_waiting || state == nw_connection_state_failed || state == nw_connection_state_cancelled) {
            pthread_mutex_lock(&c->mu);
            c->failed = 1;
            if (c->ready_state == 0) {
                c->ready_state = -1;
                if (c->connect_sem != NULL) {
                    dispatch_semaphore_signal(c->connect_sem);
                    c->connect_sem = NULL;
                }
            }
            pthread_cond_broadcast(&c->cond);
            pthread_mutex_unlock(&c->mu);
        }
    });

    nw_connection_start(conn);

    dispatch_time_t wait_until = timeout_ms == 0
        ? DISPATCH_TIME_FOREVER
        : dispatch_time(DISPATCH_TIME_NOW, (int64_t)(timeout_ms * 1000000ULL));
    long timed_out = dispatch_semaphore_wait(sem, wait_until);

    pthread_mutex_lock(&c->mu);
    c->connect_sem = NULL;
    int ok = (timed_out == 0 && c->ready_state == 1);
    if (ok) {
        mxr_apple_arm_receive(c);
    }
    pthread_mutex_unlock(&c->mu);
    dispatch_release(sem);

    if (!ok) {
        nw_connection_set_state_changed_handler(conn, NULL);
        nw_connection_cancel(conn);
        dispatch_sync(queue, ^{});
        pthread_mutex_destroy(&c->mu);
        pthread_cond_destroy(&c->cond);
        free(c->buf);
        free(c);
        dispatch_release(queue);
        nw_release(conn);
        return timed_out != 0 ? -2 : -1;
    }

    int64_t slot = -1;
    pthread_mutex_lock(&g_table_mu);
    for (int i = 0; i < MXR_TLS_MAX_CONNS; i++) {
        if (g_conns[i] == NULL) {
            g_conns[i] = c;
            slot = (int64_t)(i + 1);
            break;
        }
    }
    pthread_mutex_unlock(&g_table_mu);

    if (slot < 0) {
        nw_connection_set_state_changed_handler(conn, NULL);
        nw_connection_cancel(conn);
        dispatch_sync(queue, ^{});
        pthread_mutex_destroy(&c->mu);
        pthread_cond_destroy(&c->cond);
        free(c->buf);
        free(c);
        dispatch_release(queue);
        nw_release(conn);
        return -1;
    }
    return slot;
}

int32_t mxr_tls_write_all(int64_t handle, const uint8_t *buf, size_t len, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    dispatch_data_t data = dispatch_data_create(buf, len, c->queue, DISPATCH_DATA_DESTRUCTOR_DEFAULT);
    if (!data) {
        return -1;
    }
    MxrSendState *st = (MxrSendState *)calloc(1, sizeof(MxrSendState));
    if (!st) {
        dispatch_release(data);
        return -1;
    }
    st->status = -1;
    st->sem = dispatch_semaphore_create(0);
    if (!st->sem) {
        free(st);
        dispatch_release(data);
        return -1;
    }
    pthread_mutex_init(&st->mu, NULL);

    nw_connection_send(c->conn, data, NW_CONNECTION_DEFAULT_MESSAGE_CONTEXT, true, ^(nw_error_t error) {
        pthread_mutex_lock(&st->mu);
        st->status = (error == NULL) ? 0 : -1;
        st->done = 1;
        int should_free = st->abandoned;
        if (!should_free) {
            dispatch_semaphore_signal(st->sem);
        }
        pthread_mutex_unlock(&st->mu);
        if (should_free) {
            pthread_mutex_destroy(&st->mu);
            dispatch_release(st->sem);
            free(st);
        }
    });
    dispatch_release(data);

    dispatch_time_t wait_until = timeout_ms == 0
        ? DISPATCH_TIME_FOREVER
        : dispatch_time(DISPATCH_TIME_NOW, (int64_t)(timeout_ms * 1000000ULL));
    long timed_out = dispatch_semaphore_wait(st->sem, wait_until);

    pthread_mutex_lock(&st->mu);
    int done = st->done;
    int32_t status = st->status;
    if (!done) {
        st->abandoned = 1;
        pthread_mutex_unlock(&st->mu);
        return -2;
    }
    pthread_mutex_unlock(&st->mu);
    pthread_mutex_destroy(&st->mu);
    dispatch_release(st->sem);
    free(st);
    if (timed_out != 0 && !done) {
        return -2;
    }
    return status;
}

int32_t mxr_tls_poll_read(int64_t handle, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c) {
        return -1;
    }
    pthread_mutex_lock(&c->mu);
    if (c->len > c->off || c->eof || c->failed || c->closed) {
        int res = c->failed ? -1 : 1;
        pthread_mutex_unlock(&c->mu);
        return res;
    }
    mxr_apple_arm_receive(c);
    struct timespec ts;
    if (timeout_ms > 0) {
        if (mxr_abs_timeout(&ts, timeout_ms) != 0) {
            pthread_mutex_unlock(&c->mu);
            return -1;
        }
    }
    int rc = 0;
    while (c->len == c->off && !c->eof && !c->failed && !c->closed) {
        if (timeout_ms == 0) {
            pthread_mutex_unlock(&c->mu);
            return 0;
        }
        rc = pthread_cond_timedwait(&c->cond, &c->mu, &ts);
        if (rc == ETIMEDOUT) {
            break;
        }
    }
    int ready = (c->len > c->off || c->eof || c->closed) ? 1 : (c->failed ? -1 : 0);
    pthread_mutex_unlock(&c->mu);
    return ready;
}

int64_t mxr_tls_read(int64_t handle, uint8_t *buf, size_t len, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c || !buf) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    pthread_mutex_lock(&c->mu);
    struct timespec ts;
    if (timeout_ms > 0 && mxr_abs_timeout(&ts, timeout_ms) != 0) {
        pthread_mutex_unlock(&c->mu);
        return -1;
    }
    while (c->len == c->off && !c->eof && !c->failed && !c->closed) {
        mxr_apple_arm_receive(c);
        int rc = timeout_ms == 0
            ? pthread_cond_wait(&c->cond, &c->mu)
            : pthread_cond_timedwait(&c->cond, &c->mu, &ts);
        if (rc == ETIMEDOUT) {
            pthread_mutex_unlock(&c->mu);
            return -2;
        }
    }
    size_t avail = c->len - c->off;
    if (avail > 0) {
        size_t take = avail < len ? avail : len;
        memcpy(buf, c->buf + c->off, take);
        c->off += take;
        if (c->off == c->len) {
            c->off = 0;
            c->len = 0;
        }
        mxr_apple_arm_receive(c);
        pthread_mutex_unlock(&c->mu);
        return (int64_t)take;
    }
    int64_t result = c->failed ? -1 : 0;
    pthread_mutex_unlock(&c->mu);
    return result;
}

void mxr_tls_close(int64_t handle) {
    if (handle <= 0 || handle > MXR_TLS_MAX_CONNS) {
        return;
    }
    pthread_mutex_lock(&g_table_mu);
    MxrTlsConn *c = g_conns[handle - 1];
    g_conns[handle - 1] = NULL;
    pthread_mutex_unlock(&g_table_mu);
    if (!c) {
        return;
    }
    pthread_mutex_lock(&c->mu);
    c->closed = 1;
    pthread_cond_broadcast(&c->cond);
    pthread_mutex_unlock(&c->mu);

    nw_connection_set_state_changed_handler(c->conn, NULL);
    nw_connection_cancel(c->conn);
    dispatch_sync(c->queue, ^{});

    pthread_mutex_destroy(&c->mu);
    pthread_cond_destroy(&c->cond);
    free(c->buf);
    dispatch_release(c->queue);
    nw_release(c->conn);
    free(c);
}

int32_t mxr_tls_sha1(const uint8_t *data, size_t len, uint8_t *out, size_t out_len) {
    if (!out || out_len < CC_SHA1_DIGEST_LENGTH) {
        return -1;
    }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    CC_SHA1(data, (CC_LONG)len, out);
#pragma clang diagnostic pop
    return 0;
}

int32_t mxr_tls_random(uint8_t *out, size_t len) {
    if (!out) {
        return -1;
    }
    arc4random_buf(out, len);
    return 0;
}

#else

typedef struct {
    int fd;
    SSL_CTX *ctx;
    SSL *ssl;
} MxrTlsConn;

static MxrTlsConn *g_conns[MXR_TLS_MAX_CONNS];

static uint64_t mxr_now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000ULL + (uint64_t)(ts.tv_nsec / 1000000L);
}

static int mxr_poll_fd(int fd, short events, uint64_t deadline_ms, int has_deadline) {
    for (;;) {
        int wait_ms = -1;
        if (has_deadline) {
            uint64_t now = mxr_now_ms();
            if (now >= deadline_ms) {
                return 0;
            }
            uint64_t rem = deadline_ms - now;
            wait_ms = rem > 2147483647ULL ? 2147483647 : (int)rem;
        }
        struct pollfd pfd;
        pfd.fd = fd;
        pfd.events = events;
        pfd.revents = 0;
        int rc = poll(&pfd, 1, wait_ms);
        if (rc < 0 && errno == EINTR) {
            continue;
        }
        return rc;
    }
}

static MxrTlsConn *mxr_lookup_conn(int64_t handle) {
    if (handle <= 0 || handle > MXR_TLS_MAX_CONNS) {
        return NULL;
    }
    pthread_mutex_lock(&g_table_mu);
    MxrTlsConn *c = g_conns[handle - 1];
    pthread_mutex_unlock(&g_table_mu);
    return c;
}

int64_t mxr_tls_connect(const uint8_t *host_ptr, size_t host_len, uint16_t port, uint64_t timeout_ms) {
    char host[256];
    if (mxr_copy_host(host_ptr, host_len, host, sizeof(host)) != 0 || port == 0) {
        return -1;
    }
    char port_buf[16];
    snprintf(port_buf, sizeof(port_buf), "%u", (unsigned)port);

    struct addrinfo hints;
    memset(&hints, 0, sizeof(hints));
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_family = AF_UNSPEC;

    struct addrinfo *res = NULL;
    if (getaddrinfo(host, port_buf, &hints, &res) != 0 || !res) {
        return -1;
    }

    int has_deadline = timeout_ms > 0;
    uint64_t deadline = has_deadline ? mxr_now_ms() + timeout_ms : 0;
    int fd = -1;
    int timed_out = 0;

    for (struct addrinfo *it = res; it != NULL; it = it->ai_next) {
        int s = socket(it->ai_family, it->ai_socktype | SOCK_NONBLOCK | SOCK_CLOEXEC, it->ai_protocol);
        if (s < 0) {
            continue;
        }
        int rc = connect(s, it->ai_addr, it->ai_addrlen);
        if (rc == 0) {
            fd = s;
            break;
        }
        if (errno == EINPROGRESS) {
            int pr = mxr_poll_fd(s, POLLOUT, deadline, has_deadline);
            if (pr > 0) {
                int so_err = 0;
                socklen_t slen = sizeof(so_err);
                if (getsockopt(s, SOL_SOCKET, SO_ERROR, &so_err, &slen) == 0 && so_err == 0) {
                    fd = s;
                    break;
                }
            } else if (pr == 0) {
                timed_out = 1;
            }
        }
        close(s);
    }
    freeaddrinfo(res);

    if (fd < 0) {
        return timed_out ? -2 : -1;
    }

    SSL_CTX *ctx = SSL_CTX_new(TLS_client_method());
    if (!ctx) {
        close(fd);
        return -1;
    }
    if (SSL_CTX_set_min_proto_version(ctx, TLS1_2_VERSION) != 1 ||
        SSL_CTX_set_default_verify_paths(ctx) != 1) {
        SSL_CTX_free(ctx);
        close(fd);
        return -1;
    }
    SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER, NULL);

    SSL *ssl = SSL_new(ctx);
    if (!ssl) {
        SSL_CTX_free(ctx);
        close(fd);
        return -1;
    }
    X509_VERIFY_PARAM *param = SSL_get0_param(ssl);
    if (X509_VERIFY_PARAM_set1_ip_asc(param, host) != 1) {
        if (SSL_set_tlsext_host_name(ssl, host) != 1 || SSL_set1_host(ssl, host) != 1) {
            SSL_free(ssl);
            SSL_CTX_free(ctx);
            close(fd);
            return -1;
        }
    }
    if (SSL_set_fd(ssl, fd) != 1) {
        SSL_free(ssl);
        SSL_CTX_free(ctx);
        close(fd);
        return -1;
    }

    for (;;) {
        int rc = SSL_connect(ssl);
        if (rc == 1) {
            break;
        }
        int err = SSL_get_error(ssl, rc);
        if (err == SSL_ERROR_WANT_READ || err == SSL_ERROR_WANT_WRITE) {
            short ev = err == SSL_ERROR_WANT_READ ? POLLIN : POLLOUT;
            int pr = mxr_poll_fd(fd, ev, deadline, has_deadline);
            if (pr > 0) {
                continue;
            }
            SSL_free(ssl);
            SSL_CTX_free(ctx);
            close(fd);
            return pr == 0 ? -2 : -1;
        }
        SSL_free(ssl);
        SSL_CTX_free(ctx);
        close(fd);
        return -1;
    }

    if (SSL_get_verify_result(ssl) != X509_V_OK) {
        SSL_shutdown(ssl);
        SSL_free(ssl);
        SSL_CTX_free(ctx);
        close(fd);
        return -1;
    }

    MxrTlsConn *c = (MxrTlsConn *)calloc(1, sizeof(MxrTlsConn));
    if (!c) {
        SSL_shutdown(ssl);
        SSL_free(ssl);
        SSL_CTX_free(ctx);
        close(fd);
        return -1;
    }
    c->fd = fd;
    c->ctx = ctx;
    c->ssl = ssl;

    int64_t slot = -1;
    pthread_mutex_lock(&g_table_mu);
    for (int i = 0; i < MXR_TLS_MAX_CONNS; i++) {
        if (g_conns[i] == NULL) {
            g_conns[i] = c;
            slot = (int64_t)(i + 1);
            break;
        }
    }
    pthread_mutex_unlock(&g_table_mu);

    if (slot < 0) {
        SSL_shutdown(ssl);
        SSL_free(ssl);
        SSL_CTX_free(ctx);
        close(fd);
        free(c);
        return -1;
    }
    return slot;
}

int32_t mxr_tls_write_all(int64_t handle, const uint8_t *buf, size_t len, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c || (!buf && len > 0)) {
        return -1;
    }
    int has_deadline = timeout_ms > 0;
    uint64_t deadline = has_deadline ? mxr_now_ms() + timeout_ms : 0;
    size_t sent = 0;
    while (sent < len) {
        size_t chunk = len - sent;
        if (chunk > 1073741824ULL) {
            chunk = 1073741824ULL;
        }
        int rc = SSL_write(c->ssl, buf + sent, (int)chunk);
        if (rc > 0) {
            sent += (size_t)rc;
            continue;
        }
        int err = SSL_get_error(c->ssl, rc);
        if (err == SSL_ERROR_WANT_READ || err == SSL_ERROR_WANT_WRITE) {
            short ev = err == SSL_ERROR_WANT_READ ? POLLIN : POLLOUT;
            int pr = mxr_poll_fd(c->fd, ev, deadline, has_deadline);
            if (pr > 0) {
                continue;
            }
            return pr == 0 ? -2 : -1;
        }
        return -1;
    }
    return 0;
}

int32_t mxr_tls_poll_read(int64_t handle, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c) {
        return -1;
    }
    if (SSL_pending(c->ssl) > 0) {
        return 1;
    }
    uint64_t deadline = mxr_now_ms() + timeout_ms;
    int pr = mxr_poll_fd(c->fd, POLLIN, deadline, 1);
    if (pr > 0) {
        return 1;
    }
    return pr == 0 ? 0 : -1;
}

int64_t mxr_tls_read(int64_t handle, uint8_t *buf, size_t len, uint64_t timeout_ms) {
    MxrTlsConn *c = mxr_lookup_conn(handle);
    if (!c || !buf) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    int has_deadline = timeout_ms > 0;
    uint64_t deadline = has_deadline ? mxr_now_ms() + timeout_ms : 0;
    int want = len > 65536ULL ? 65536 : (int)len;
    for (;;) {
        int rc = SSL_read(c->ssl, buf, want);
        if (rc > 0) {
            return (int64_t)rc;
        }
        int err = SSL_get_error(c->ssl, rc);
        if (err == SSL_ERROR_ZERO_RETURN) {
            return 0;
        }
        if (err == SSL_ERROR_WANT_READ || err == SSL_ERROR_WANT_WRITE) {
            short ev = err == SSL_ERROR_WANT_READ ? POLLIN : POLLOUT;
            int pr = mxr_poll_fd(c->fd, ev, deadline, has_deadline);
            if (pr > 0) {
                continue;
            }
            return pr == 0 ? -2 : -1;
        }
        return -1;
    }
}

void mxr_tls_close(int64_t handle) {
    if (handle <= 0 || handle > MXR_TLS_MAX_CONNS) {
        return;
    }
    pthread_mutex_lock(&g_table_mu);
    MxrTlsConn *c = g_conns[handle - 1];
    g_conns[handle - 1] = NULL;
    pthread_mutex_unlock(&g_table_mu);
    if (!c) {
        return;
    }
    SSL_shutdown(c->ssl);
    SSL_free(c->ssl);
    SSL_CTX_free(c->ctx);
    close(c->fd);
    free(c);
}

int32_t mxr_tls_sha1(const uint8_t *data, size_t len, uint8_t *out, size_t out_len) {
    if (!out || out_len < 20) {
        return -1;
    }
    unsigned int digest_len = 0;
    if (EVP_Digest(data, len, out, &digest_len, EVP_sha1(), NULL) != 1 || digest_len != 20) {
        return -1;
    }
    return 0;
}

int32_t mxr_tls_random(uint8_t *out, size_t len) {
    if (!out) {
        return -1;
    }
    if (len == 0) {
        return 0;
    }
    return RAND_bytes(out, (int)len) == 1 ? 0 : -1;
}

#endif
