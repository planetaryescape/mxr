#include <arpa/inet.h>
#include <curl/curl.h>
#include <fcntl.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
#include "live.h"

typedef struct {
    uint8_t *data;
    size_t len;
    size_t cap;
    size_t limit;
    long status;
    int scope;
    int blocked;
    int oversized;
    uint8_t headers[16384];
    size_t headers_len;
    uint64_t live;
} HttpBuffer;

static int ipv4_scope(uint32_t ip) {
    uint32_t a = ip >> 24;
    uint32_t b = ip >> 16;
    uint32_t c = ip >> 8;
    if (a == 127) return 1;
    if (a == 0 || a == 10 || a >= 224 || b == 0xa9fe || b == 0xc0a8 ||
        (b >= 0xac10 && b <= 0xac1f) || (b >= 0x6440 && b <= 0x647f) ||
        b == 0xc612 || b == 0xc613 || c == 0xc00000 || c == 0xc00002 ||
        c == 0xc63364 || c == 0xcb0071 || c == 0xc05863) return -1;
    return 0;
}

static int ipv6_scope(const struct in6_addr *addr) {
    if (IN6_IS_ADDR_LOOPBACK(addr)) return 1;
    const uint8_t *v = addr->s6_addr;
    if (IN6_IS_ADDR_V4MAPPED(addr)) {
        uint32_t ip;
        memcpy(&ip, v + 12, 4);
        return ipv4_scope(ntohl(ip));
    }
    if ((v[0] & 0xe0) != 0x20 || (v[0] == 0x20 && v[1] == 0x02) ||
        (v[0] == 0x20 && v[1] == 0x01 && (v[2] < 2 || (v[2] == 0x0d && v[3] == 0xb8))))
        return -1;
    return 0;
}

int32_t mx_loopback_ip(const uint8_t *data, size_t n) {
    char host[INET6_ADDRSTRLEN];
    if (!n || n >= sizeof host || memchr(data, 0, n)) return 0;
    memcpy(host, data, n);
    host[n] = 0;
    struct in6_addr v6;
    struct in_addr v4;
    if (inet_pton(AF_INET, host, &v4) == 1) return ipv4_scope(ntohl(v4.s_addr)) == 1;
    return inet_pton(AF_INET6, host, &v6) == 1 && ipv6_scope(&v6) == 1;
}

static curl_socket_t http_socket(void *args, curlsocktype purpose, struct curl_sockaddr *addr) {
    HttpBuffer *buf = args;
    int scope;
    if (purpose != CURLSOCKTYPE_IPCXN) return CURL_SOCKET_BAD;
    if (addr->family == AF_INET && addr->addrlen >= sizeof(struct sockaddr_in)) {
        const struct sockaddr_in *v4 = (struct sockaddr_in *)&addr->addr;
        scope = ipv4_scope(ntohl(v4->sin_addr.s_addr));
    } else if (addr->family == AF_INET6 && addr->addrlen >= sizeof(struct sockaddr_in6)) {
        const struct sockaddr_in6 *v6 = (struct sockaddr_in6 *)&addr->addr;
        scope = ipv6_scope(&v6->sin6_addr);
    } else return CURL_SOCKET_BAD;
    if (buf->scope != 2 && buf->scope != scope) {
        buf->blocked = 1;
        return CURL_SOCKET_BAD;
    }
    int fd = socket(addr->family, addr->socktype, addr->protocol);
    if (fd < 0) return CURL_SOCKET_BAD;
    if (fcntl(fd, F_SETFD, FD_CLOEXEC) == -1) {
        close(fd);
        return CURL_SOCKET_BAD;
    }
    return fd;
}

static size_t http_header(char *data, size_t size, size_t count, void *dest) {
    HttpBuffer *b = dest;
    if (count && size > SIZE_MAX / count) return 0;
    size_t n = size * count;
    if (n >= 5 && !memcmp(data, "HTTP/", 5)) b->headers_len = 0;
    if (n <= sizeof(b->headers) - b->headers_len) {
        memcpy(b->headers + b->headers_len, data, n);
        b->headers_len += n;
    }
    return n;
}

static size_t http_write(void *data, size_t size, size_t count, void *dest) {
    HttpBuffer *buf = dest;
    if (count && size > (buf->limit - buf->len) / count) {
        buf->oversized = 1;
        return 0;
    }
    size_t n = size * count;
    if (n && n + buf->len > buf->cap) {
        size_t cap = (n + buf->len) * 2;
        if (cap > buf->limit) cap = buf->limit;
        uint8_t *resized = realloc(buf->data, cap);
        if (!resized) return 0;
        buf->data = resized;
        buf->cap = cap;
    }
    if (n && buf->live && !live_write(buf->live, data, n)) return 0;
    if (n) memcpy(buf->data + buf->len, data, n);
    buf->len += n;
    return n;
}

static char *http_string(const uint8_t *text, size_t n) {
    if (n > INT_MAX || (n && (memchr(text, 0, n) || memchr(text, '\r', n) || memchr(text, '\n', n)))) return NULL;
    char *out = malloc(n + 1);
    if (!out) return NULL;
    if (n) memcpy(out, text, n);
    out[n] = 0;
    return out;
}

static int add_header(struct curl_slist **headers, const char *value) {
    struct curl_slist *next = curl_slist_append(*headers, value);
    if (!next) return 0;
    *headers = next;
    return 1;
}

int64_t mx_http(const uint8_t *url, size_t url_n, const uint8_t *type, size_t type_n,
                const uint8_t *auth, size_t auth_n, const uint8_t *body, size_t body_n,
                const uint8_t *cert, size_t cert_n, const uint8_t *method, size_t method_n,
                const uint8_t *extra, size_t extra_n, int32_t scope, uint64_t limit, uint64_t timeout_ms, uint64_t live) {
    if (scope < 0 || scope > 5 || limit > 67108864 || body_n > 67108864) return 0;
    CURL *h = curl_easy_init();
    HttpBuffer *b = calloc(1, sizeof(*b));
    char *address = http_string(url, url_n);
    char *content = http_string(type, type_n);
    char *credentials = http_string(auth, auth_n);
    char *ca = http_string(cert, cert_n);
    char *verb = http_string(method, method_n);
    struct curl_slist *headers = NULL;
    int ok = 0;
    if (!h || !b || !address || !content || !credentials || !ca || !verb) goto done;
    size_t start = 0;
    while (start < extra_n) {
        size_t end = start;
        while (end < extra_n && extra[end] != '\n') end++;
        char *header = http_string(extra + start, end - start);
        if (!header) goto done;
        int added = add_header(&headers, header);
        free(header);
        if (!added) goto done;
        start = end + 1;
    }
    const int article = scope == 3;
    if (article && (auth_n || type_n || body_n || cert_n || strcmp(verb, "GET"))) goto done;
    const int model = scope == 4 || scope == 5;
    b->scope = article ? 0 : model ? (scope == 4 ? 1 : 2) : scope;
    b->limit = limit;
    if (auth_n && !add_header(&headers, credentials)) goto done;
    if (type_n && (!add_header(&headers, content) || !add_header(&headers, "Expect:"))) goto done;
    if (curl_easy_setopt(h, CURLOPT_URL, address) ||
        curl_easy_setopt(h, CURLOPT_HTTPHEADER, headers) ||
        curl_easy_setopt(h, CURLOPT_PROXY, "") ||
        curl_easy_setopt(h, CURLOPT_DISALLOW_USERNAME_IN_URL, 1L) ||
        curl_easy_setopt(h, CURLOPT_FOLLOWLOCATION, 0L) ||
        curl_easy_setopt(h, CURLOPT_NOSIGNAL, 1L) ||
        curl_easy_setopt(h, CURLOPT_SSL_VERIFYHOST, 2L) ||
        curl_easy_setopt(h, CURLOPT_SSL_VERIFYPEER, 1L) ||
        curl_easy_setopt(h, CURLOPT_CONNECTTIMEOUT_MS, 5000L) ||
        curl_easy_setopt(h, CURLOPT_TIMEOUT_MS, (long)timeout_ms) ||
        curl_easy_setopt(h, CURLOPT_OPENSOCKETFUNCTION, http_socket) ||
        curl_easy_setopt(h, CURLOPT_OPENSOCKETDATA, b) ||
        curl_easy_setopt(h, CURLOPT_HEADERFUNCTION, http_header) ||
        curl_easy_setopt(h, CURLOPT_HEADERDATA, b) ||
        curl_easy_setopt(h, CURLOPT_WRITEFUNCTION, http_write) ||
        curl_easy_setopt(h, CURLOPT_WRITEDATA, b)) goto done;
#if LIBCURL_VERSION_NUM >= 0x075500
    if (curl_easy_setopt(h, CURLOPT_PROTOCOLS_STR, (scope == 1 || article || model) ? "http,https" : "https")) goto done;
#else
    if (curl_easy_setopt(h, CURLOPT_PROTOCOLS, (long)((scope == 1 || article || model) ? CURLPROTO_HTTP | CURLPROTO_HTTPS : CURLPROTO_HTTPS))) goto done;
#endif
    if (cert_n && curl_easy_setopt(h, CURLOPT_CAINFO, ca)) goto done;
    if (type_n && (curl_easy_setopt(h, CURLOPT_POSTFIELDSIZE_LARGE, (curl_off_t)body_n) ||
                   curl_easy_setopt(h, CURLOPT_POSTFIELDS, body_n ? (const char *)body : ""))) goto done;
    if (method_n && curl_easy_setopt(h, CURLOPT_CUSTOMREQUEST, verb)) goto done;
    if (!strcmp(verb, "HEAD") && curl_easy_setopt(h, CURLOPT_NOBODY, 1L)) goto done;
    b->live = live;
    if (live && (curl_easy_setopt(h, CURLOPT_NOPROGRESS, 0L) ||
                 curl_easy_setopt(h, CURLOPT_XFERINFOFUNCTION, live_progress) ||
                 curl_easy_setopt(h, CURLOPT_XFERINFODATA, &b->live))) goto done;
    CURLcode result = curl_easy_perform(h);
    if (!result && !curl_easy_getinfo(h, CURLINFO_RESPONSE_CODE, &b->status)) ok = 1;
    if (result && model) {
        b->status = b->oversized ? -3 : result == CURLE_OPERATION_TIMEDOUT ? -5 : b->blocked ? -1 : -4;
        b->len = 0;
        b->headers_len = 0;
        ok = 1;
    }
    if (result && article) {
        b->status = b->oversized ? -3 : result == CURLE_COULDNT_RESOLVE_HOST ? -2 : b->blocked ? -1 : -4;
        b->len = 0;
        b->headers_len = 0;
        ok = 1;
    }
done:
    if (h) curl_easy_cleanup(h);
    curl_slist_free_all(headers);
    free(address);
    free(content);
    free(credentials);
    free(ca);
    free(verb);
    if (!ok) {
        if (b) free(b->data);
        free(b);
        return 0;
    }
    return (int64_t)(intptr_t)b;
}

int64_t mx_http_status(int64_t handle) {
    return ((HttpBuffer *)(intptr_t)handle)->status;
}

uint64_t mx_http_size(int64_t handle) {
    return ((HttpBuffer *)(intptr_t)handle)->len;
}

int32_t mx_http_copy(int64_t handle, uint8_t *out, size_t n) {
    HttpBuffer *buf = (HttpBuffer *)(intptr_t)handle;
    if (n != buf->len) return -1;
    if (n) memcpy(out, buf->data, n);
    return 0;
}

uint64_t mx_http_headers(int64_t handle, uint8_t *out, size_t cap) {
    HttpBuffer *buf = (HttpBuffer *)(intptr_t)handle;
    if (buf->headers_len > cap) return 0;
    memcpy(out, buf->headers, buf->headers_len);
    return buf->headers_len;
}

void mx_http_free(int64_t handle) {
    HttpBuffer *buf = (HttpBuffer *)(intptr_t)handle;
    free(buf->data);
    free(buf);
}
