#include <pthread.h>

typedef struct LiveResponse {
    uint64_t id;
    uint8_t *data;
    size_t len;
    size_t ready;
    size_t cap;
    struct LiveResponse *next;
} LiveResponse;

static pthread_mutex_t live_mutex = PTHREAD_MUTEX_INITIALIZER;
static LiveResponse *live_head;
static uint64_t live_serial;

static LiveResponse *live_find(uint64_t id) {
    for (LiveResponse *p = live_head; p; p = p->next) {
        if (p->id == id) return p;
    }
    return NULL;
}

uint64_t mx_live_new(void) {
    LiveResponse *p = calloc(1, sizeof(*p));
    if (!p) return 0;
    pthread_mutex_lock(&live_mutex);
    uint64_t id = ++live_serial;
    p->id = id;
    p->next = live_head;
    live_head = p;
    pthread_mutex_unlock(&live_mutex);
    return id;
}

void mx_live_close(uint64_t id) {
    pthread_mutex_lock(&live_mutex);
    LiveResponse **link = &live_head;
    while (*link && (*link)->id != id) link = &(*link)->next;
    LiveResponse *p = *link;
    if (p) *link = p->next;
    pthread_mutex_unlock(&live_mutex);
    if (p) {
        free(p->data);
        free(p);
    }
}

uint64_t mx_live_ready(uint64_t id) {
    pthread_mutex_lock(&live_mutex);
    LiveResponse *p = live_find(id);
    size_t n = p ? p->ready : 0;
    pthread_mutex_unlock(&live_mutex);
    return n;
}

uint64_t mx_live_read(uint64_t id, uint8_t *out, size_t len) {
    pthread_mutex_lock(&live_mutex);
    LiveResponse *p = live_find(id);
    size_t n = p && p->ready >= len && len && p->data[len - 1] == '\n' ? len : 0;
    if (n) {
        memcpy(out, p->data, n);
        p->len -= n;
        p->ready -= n;
        memmove(p->data, p->data + n, p->len);
    }
    pthread_mutex_unlock(&live_mutex);
    return n;
}

static int live_write(uint64_t id, const uint8_t *data, size_t n) {
    pthread_mutex_lock(&live_mutex);
    LiveResponse *p = live_find(id);
    int ok = 0;
    if (!p || n > 16777216 - p->len) goto done;
    if (n + p->len > p->cap) {
        size_t cap = 2 * (n + p->len);
        if (cap > 16777216) cap = 16777216;
        uint8_t *fresh = realloc(p->data, cap);
        if (!fresh) goto done;
        p->data = fresh;
        p->cap = cap;
    }
    memcpy(p->data + p->len, data, n);
    for (size_t i = n; i; i--) {
        if (data[i - 1] == '\n') {
            p->ready = p->len + i;
            break;
        }
    }
    p->len += n;
    ok = 1;
done:
    pthread_mutex_unlock(&live_mutex);
    return ok;
}

static int live_progress(void *raw, curl_off_t total, curl_off_t read, curl_off_t uploading, curl_off_t sent) {
    (void)total;
    (void)read;
    (void)uploading;
    (void)sent;
    pthread_mutex_lock(&live_mutex);
    int stopped = !live_find(*(uint64_t *)raw);
    pthread_mutex_unlock(&live_mutex);
    return stopped;
}
