#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <pthread.h>
#include <time.h>
#include <errno.h>

#ifdef __APPLE__
#include <Network/Network.h>
#include <dispatch/dispatch.h>
#include <CommonCrypto/CommonDigest.h>
#include <sys/time.h>
#else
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

static pthread_mutex_t g_table_mu = PTHREAD_MUTEX_INITIALIZER;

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

#ifdef __APPLE__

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
