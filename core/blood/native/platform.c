#define _GNU_SOURCE
#include <arpa/inet.h>
#include <ctype.h>
#include <curl/curl.h>
#include <errno.h>
#include <fcntl.h>
#include <fnmatch.h>
#include <iconv.h>
#include <limits.h>
#include <netdb.h>
#include <openssl/ssl.h>
#include <poll.h>
#include <signal.h>
#include <sqlite3.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/un.h>
#include <time.h>
#include <unicode/ucal.h>
#include <termios.h>
#include <unistd.h>

static volatile sig_atomic_t stopping;

static void request_stop(int sig) {
    (void)sig;
    stopping = 1;
}

#include <sys/wait.h>

int32_t mx_child_status(uint32_t pid) {
    if (pid <= 1 || pid > INT32_MAX) return -1;
    int status;
    pid_t result;
    do {
        result = waitpid((pid_t)pid, &status, WNOHANG);
    } while (result < 0 && errno == EINTR);
    if (result == 0) return 0;
    if (result < 0 || !WIFEXITED(status)) return -1;
    return WEXITSTATUS(status) == 0 ? 1 : -WEXITSTATUS(status);
}

void mx_init(void) {
    umask(0077);
    signal(SIGPIPE, SIG_IGN);
    signal(SIGINT, request_stop);
    signal(SIGTERM, request_stop);
}

int64_t mx_prompt(uint8_t *out, size_t cap, int32_t secret) {
    struct termios original;
    if (!cap || tcgetattr(STDIN_FILENO, &original)) return -1;
    struct termios hidden = original;
    hidden.c_lflag &= ~(ECHO | ECHONL);
    if (secret && tcsetattr(STDIN_FILENO, TCSAFLUSH, &hidden)) return -1;
    ssize_t n = -1;
    struct pollfd wait = {STDIN_FILENO, POLLIN, 0};
    while (!stopping) {
        int ready = poll(&wait, 1, 200);
        if (!ready || (ready < 0 && errno == EINTR)) continue;
        if (ready > 0) n = read(STDIN_FILENO, out, cap);
        break;
    }
    if (secret && tcsetattr(STDIN_FILENO, TCSAFLUSH, &original)) return -1;
    return n < 0 || (size_t)n == cap ? -1 : n;
}

int32_t mx_stopped(void) { return stopping; }
int64_t mx_pid(void) { return getpid(); }

static char *cstring(const uint8_t *p, size_t n) {
    if (n > INT_MAX || (n && memchr(p, 0, n))) return NULL;
    char *s = malloc(n + 1);
    if (!s) return NULL;
    if (n) memcpy(s, p, n);
    s[n] = 0;
    return s;
}

static int wait_fd(int fd, short events, int ms) {
    struct pollfd watch = { fd, events, 0 };
    int n;
    do n = poll(&watch, 1, ms); while (n < 0 && errno == EINTR && !stopping);
    return n;
}

static int64_t stream(int fd) {
    if (fd < 0) return -1;
    struct timeval limit = { 10, 0 };
    if (fcntl(fd, F_SETFD, FD_CLOEXEC) < 0 ||
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &limit, sizeof(limit)) ||
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &limit, sizeof(limit))) {
        close(fd);
        return -1;
    }
    return fd;
}

int64_t mx_lock(const uint8_t *path, size_t len) {
    char *file = cstring(path, len);
    if (!file) return -1;
    int fd = open(file, O_CREAT | O_RDWR | O_NOFOLLOW | O_CLOEXEC, 0600);
    free(file);
    if (fd < 0) return -1;
    if (flock(fd, LOCK_EX | LOCK_NB)) {
        close(fd);
        return -1;
    }
    return fd;
}

static struct stat bound_socket;

int32_t mx_unbind(const uint8_t *path, size_t len) {
    char *file = cstring(path, len);
    if (!file) return -1;
    struct stat info;
    int result = lstat(file, &info);
    if (result == 0 && info.st_dev == bound_socket.st_dev && info.st_ino == bound_socket.st_ino && S_ISSOCK(info.st_mode))
        result = unlink(file);
    if (result != 0 && errno == ENOENT) result = 0;
    free(file);
    return result;
}

static int remove_stale(struct sockaddr_un *addr) {
    struct stat old, current;
    if (lstat(addr->sun_path, &old) || !S_ISSOCK(old.st_mode) || old.st_uid != geteuid()) return -1;
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    int stale = connect(fd, (struct sockaddr *)addr, sizeof(*addr)) < 0 && errno == ECONNREFUSED;
    close(fd);
    if (!stale || lstat(addr->sun_path, &current) || old.st_dev != current.st_dev || old.st_ino != current.st_ino) return -1;
    return unlink(addr->sun_path);
}

int64_t mx_local(const uint8_t *path, size_t len, int32_t server) {
    struct sockaddr_un addr = { .sun_family = AF_UNIX };
    if (!len || len >= sizeof(addr.sun_path) || memchr(path, 0, len)) return -1;
    memcpy(addr.sun_path, path, len);
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    if (server) {
        int result = bind(fd, (struct sockaddr *)&addr, sizeof(addr));
        if (result && errno == EADDRINUSE && remove_stale(&addr) == 0)
            result = bind(fd, (struct sockaddr *)&addr, sizeof(addr));
        if (!result && lstat(addr.sun_path, &bound_socket) == 0) {
            if (listen(fd, 128) == 0) {
                int64_t ready = stream(fd);
                if (ready < 0) mx_unbind(path, len);
                return ready;
            }
            mx_unbind(path, len);
        }
    } else if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) == 0) return stream(fd);
    close(fd);
    return -1;
}

int64_t mx_listen(uint16_t port) {
    struct sockaddr_in addr = {
        .sin_family = AF_INET,
        .sin_addr = { .s_addr = htonl(INADDR_LOOPBACK) },
        .sin_port = htons(port)
    };
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0) return -1;
    int on = 1;
    setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &on, sizeof(on));
    if (bind(fd, (struct sockaddr *)&addr, sizeof(addr)) || listen(fd, 128)) {
        close(fd);
        return -1;
    }
    return stream(fd);
}

uint16_t mx_port(int64_t fd) {
    struct sockaddr_in addr = {0};
    socklen_t n = sizeof(addr);
    if (getsockname((int)fd, (struct sockaddr *)&addr, &n) != 0 || addr.sin_family != AF_INET) return 0;
    return ntohs(addr.sin_port);
}

int32_t mx_equal(const uint8_t *a, size_t len, const uint8_t *b, size_t other) {
    return len == other && CRYPTO_memcmp(a, b, len) == 0;
}

int64_t mx_accept(int64_t listener) {
    return stream(accept((int)listener, NULL, NULL));
}

int64_t mx_wait(const int64_t *fds, size_t n, int32_t ms) {
    struct pollfd entries[1024];
    if (!n || n > 1024) return -2;
    for (size_t i = 0; i < n; ++i) entries[i] = (struct pollfd){ fds[i] == -2 ? STDIN_FILENO : (int)fds[i], POLLIN, 0 };
    int r = poll(entries, n, ms);
    if (r < 0 && errno != EINTR) return -2;
    if (r > 0) {
        for (size_t i = 0; i < n; ++i) if (entries[i].revents) return (int64_t)i;
    }
    return -1;
}

int64_t mx_connect(const uint8_t *host, size_t len, uint16_t port) {
    char *name = cstring(host, len);
    if (!name) return -1;
    char service[8];
    snprintf(service, sizeof(service), "%u", (unsigned)port);
    struct addrinfo hints = { .ai_family = AF_UNSPEC, .ai_socktype = SOCK_STREAM };
    struct addrinfo *addrs = NULL;
    int e = getaddrinfo(name, service, &hints, &addrs);
    free(name);
    if (e) return -1;
    int fd = -1;
    for (struct addrinfo *p = addrs; p; p = p->ai_next) {
        fd = socket(p->ai_family, p->ai_socktype, p->ai_protocol);
        if (fd < 0) continue;
        int flags = fcntl(fd, F_GETFL, 0);
        if (flags >= 0 && fcntl(fd, F_SETFL, flags | O_NONBLOCK) == 0 &&
            (connect(fd, p->ai_addr, p->ai_addrlen) == 0 ||
             (errno == EINPROGRESS && wait_fd(fd, POLLOUT, 8000) > 0))) {
            int error = 0;
            socklen_t n = sizeof(error);
            if (getsockopt(fd, SOL_SOCKET, SO_ERROR, &error, &n) == 0 && !error &&
                fcntl(fd, F_SETFL, flags) == 0) break;
        }
        close(fd);
        fd = -1;
    }
    freeaddrinfo(addrs);
    return stream(fd);
}

int64_t mx_upgrade(int64_t fd, const uint8_t *host, size_t hn, const uint8_t *pin, size_t pn) {
    if (pn && pn != 32) return 0;
    char *name = cstring(host, hn);
    if (!name) return 0;
    SSL_CTX *ctx = SSL_CTX_new(TLS_client_method());
    SSL *tls = NULL;
    int ok = 0;
    if (!ctx || !SSL_CTX_set_min_proto_version(ctx, TLS1_2_VERSION)) goto done;
    if (!pn) {
        if (SSL_CTX_set_default_verify_paths(ctx) != 1) goto done;
        SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER, NULL);
    }
    tls = SSL_new(ctx);
    if (!tls || SSL_set_fd(tls, (int)fd) != 1) goto done;
    unsigned char ip[16];
    if (inet_pton(AF_INET, name, ip) == 1 || inet_pton(AF_INET6, name, ip) == 1) {
        if (!pn && !X509_VERIFY_PARAM_set1_ip_asc(SSL_get0_param(tls), name)) goto done;
    } else if (!SSL_set_tlsext_host_name(tls, name) || (!pn && !SSL_set1_host(tls, name))) goto done;
    if (SSL_connect(tls) != 1) goto done;
    if (pn) {
        X509 *peer = SSL_get0_peer_certificate(tls);
        unsigned char digest[EVP_MAX_MD_SIZE];
        unsigned n = 0;
        if (!peer || !X509_digest(peer, EVP_sha256(), digest, &n) ||
            n != pn || CRYPTO_memcmp(pin, digest, n)) goto done;
    } else if (SSL_get_verify_result(tls) != X509_V_OK) goto done;
    ok = 1;
done:
    if (!ok) SSL_free(tls);
    SSL_CTX_free(ctx);
    free(name);
    return ok ? (int64_t)(intptr_t)tls : 0;
}

int32_t mx_offer(int64_t fd, const uint8_t *p, size_t n) {
    while (n > 0) {
        ssize_t wrote = fd == -2 ? write(STDOUT_FILENO, p, n) : send((int)fd, p, n, MSG_DONTWAIT);
        if (wrote < 0 && errno == EINTR) continue;
        if (wrote <= 0) return -1;
        n -= (size_t)wrote;
        p += wrote;
    }
    return 0;
}

int32_t mx_send(int64_t fd, int64_t handle, const uint8_t *p, size_t n) {
    SSL *tls = (SSL *)(intptr_t)handle;
    while (n) {
        int size = n < INT_MAX ? (int)n : INT_MAX;
        ssize_t r = fd == -2 ? write(STDOUT_FILENO, p, size) : tls ? SSL_write(tls, p, size) : send((int)fd, p, size, 0);
        if (r < 0 && !tls && errno == EINTR && !stopping) continue;
        if (r <= 0) return -1;
        p += r;
        n -= (size_t)r;
    }
    return 0;
}

int64_t mx_read(int64_t fd, int64_t handle, uint8_t *p, size_t n) {
    if (n > INT_MAX) return -1;
    SSL *tls = (SSL *)(intptr_t)handle;
    if (fd == -2) return read(STDIN_FILENO, p, n);
    return tls ? SSL_read(tls, p, (int)n) : recv((int)fd, p, n, 0);
}

int32_t mx_finish_send(int64_t fd) {
    return shutdown((int)fd, SHUT_WR);
}

int32_t mx_pending(int64_t handle) {
    return handle ? SSL_pending((SSL *)(intptr_t)handle) : 0;
}

void mx_close(int64_t fd, int64_t handle) {
    if (handle) SSL_free((SSL *)(intptr_t)handle);
    if (fd >= 0) close((int)fd);
}

int64_t mx_convert(const uint8_t *charset, size_t len, const uint8_t *p, size_t n, uint8_t *out, size_t cap) {
    char *name = cstring(charset, len);
    if (!name) return -1;
    iconv_t conv = iconv_open("UTF-8", name);
    free(name);
    if (conv == (iconv_t)-1) return -1;
    char *src = (char *)p;
    char *dst = (char *)out;
    size_t left = cap;
    size_t r = iconv(conv, &src, &n, &dst, &left);
    iconv_close(conv);
    return r == (size_t)-1 ? -1 : (int64_t)(cap - left);
}

int32_t mx_digest(int32_t algorithm, const uint8_t *p, size_t n, uint8_t *out, size_t cap) {
    const EVP_MD *md = algorithm == 1 ? EVP_sha1() : EVP_sha256();
    unsigned size = 0;
    if (cap != (size_t)EVP_MD_get_size(md)) return -1;
    return EVP_Digest(p, n, out, &size, md, NULL) && size == cap ? 0 : -1;
}
int64_t mx_zone(const uint8_t *p, size_t n, int64_t stamp) {
    if (n > 128) return INT64_MAX;
    time_t when = (time_t)stamp;
    struct tm parts;
    if (!n) return localtime_r(&when, &parts) ? parts.tm_gmtoff : INT64_MAX;
    UChar zone[129], canonical[256];
    for (size_t i = 0; i < n; i++) {
        if (!p[i] || p[i] > 127) return INT64_MAX;
        zone[i] = p[i];
    }
    UErrorCode err = U_ZERO_ERROR;
    UBool known = 0;
    int32_t size = ucal_getCanonicalTimeZoneID(zone, (int32_t)n, canonical, 256, &known, &err);
    if (U_FAILURE(err) || !known || size <= 0) return INT64_MAX;
    UCalendar *calendar = ucal_open(canonical, size, "en_US_POSIX", UCAL_GREGORIAN, &err);
    if (!calendar) return INT64_MAX;
    ucal_setMillis(calendar, (UDate)stamp * 1000, &err);
    int64_t offset = ucal_get(calendar, UCAL_ZONE_OFFSET, &err);
    offset += ucal_get(calendar, UCAL_DST_OFFSET, &err);
    ucal_close(calendar);
    return U_SUCCESS(err) ? offset / 1000 : INT64_MAX;
}

int64_t mx_date(const uint8_t *p, size_t n) {
    if (!n || n > 1024) return -1;
    char *text = cstring(p, n);
    if (!text) return -1;
    time_t stamp = curl_getdate(text, NULL);
    if (stamp == -1) {
        struct tm tm = {0};
        char *end = strptime(text, "%Y-%m-%dT%H:%M:%SZ", &tm);
        if (!end || *end) {
            memset(&tm, 0, sizeof(tm));
            end = strptime(text, "%d-%b-%Y %H:%M:%S %z", &tm);
        }
        if (end && !*end) {
            long offset = tm.tm_gmtoff;
            stamp = timegm(&tm) - offset;
        }
    }
    free(text);
    return (int64_t)stamp;
}

int64_t mx_format_date(int64_t seconds, int32_t format, uint8_t *out, size_t n) {
    time_t stamp = (time_t)seconds;
    struct tm tm;
    if (format == 15 || format == 16) {
        if (!localtime_r(&stamp, &tm)) return 0;
        return (int64_t)strftime((char *)out, n, format == 15 ? "%a %e %b %Y, %H:%M" : "%A %e %B %Y", &tm);
    }
    if (format == 14) {
        char date[80], zone[16];
        if (!localtime_r(&stamp, &tm) ||
            !strftime(date, sizeof date, "%a %b %e %Y %H:%M", &tm) ||
            strftime(zone, sizeof zone, "%z", &tm) != 5) return 0;
        int size = snprintf((char *)out, n, "%s %.3s:%s", date, zone, zone + 3);
        return size > 0 && (size_t)size < n ? size : 0;
    }
    if (!gmtime_r(&stamp, &tm)) return 0;
    const char *fmt = format == 1 ? "%a, %d %b %Y %H:%M:%S +0000" :
                      format == 2 ? "%a %b %e %H:%M:%S %Y" :
                      format == 3 ? "%Y%m%dT%H%M%SZ" :
                      format == 4 ? "%b %d, %Y %H:%M" :
                      format == 5 ? "%b %d %H:%M" :
                      format == 6 ? "%e %B" :
                      format == 7 ? "%A %e %B" :
                      format == 8 ? "%e %B %Y" :
                      format == 9 ? "%a %e %b, %H:%M" :
                      format == 10 ? "%H:%M" :
                      format == 11 ? "%Y-%m-%d" :
                      format == 12 ? "%e %b" :
                      format == 13 ? "%a %e %b" : "%Y-%m-%dT%H:%M:%SZ";
    return (int64_t)strftime((char *)out, n, fmt, &tm);
}

int64_t mx_seconds(void) { return (int64_t)time(NULL); }

int64_t mx_disk_free(const uint8_t *path, size_t len) {
    char *dir = cstring(path, len);
    if (!dir) return -1;
    struct statvfs stats;
    int rc = statvfs(dir, &stats);
    free(dir);
    if (rc != 0 || !stats.f_frsize || stats.f_bavail > INT64_MAX / stats.f_frsize) return -1;
    return (int64_t)stats.f_bavail * stats.f_frsize;
}


int32_t mx_glob(const uint8_t *pattern, size_t pn, const uint8_t *text, size_t tn) {
    if (pn > 16384 || memchr(pattern, 0, pn) || memchr(text, 0, tn)) return -1;
    char *p = cstring(pattern, pn);
    char *t = cstring(text, tn);
    int match = p && t ? fnmatch(p, t, 0) : -1;
    free(p);
    free(t);
    return match == 0 ? 1 : match == FNM_NOMATCH ? 0 : -1;
}
