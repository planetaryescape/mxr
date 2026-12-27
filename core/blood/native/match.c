#define PCRE2_CODE_UNIT_WIDTH 8
#include <pcre2.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <utf8proc.h>

typedef struct {
    uint8_t *bytes;
    size_t length;
    pcre2_code *code;
} Expression;

static pcre2_code *compiled(const uint8_t *text, size_t length) {
    enum { sets = 64, ways = 8 };
    static _Thread_local Expression expressions[sets][ways];
    static _Thread_local size_t next[sets];
    uint32_t hash = 2166136261u;
    for (size_t i = 0; i < length; i++) hash = (hash ^ text[i]) * 16777619u;
    size_t set = hash % sets;
    for (size_t i = 0; i < ways; i++) {
        Expression *e = &expressions[set][i];
        if (e->code && e->length == length && !memcmp(e->bytes, text, length)) return e->code;
    }
    int error;
    PCRE2_SIZE failure;
    pcre2_code *code = pcre2_compile(text, length, PCRE2_UTF | PCRE2_UCP | PCRE2_NEVER_BACKSLASH_C,
                                     &error, &failure, NULL);
    if (!code) return NULL;
    uint8_t *copy = malloc(length + 1);
    if (!copy) {
        pcre2_code_free(code);
        return NULL;
    }
    memcpy(copy, text, length);
    Expression *e = &expressions[set][next[set]++ % ways];
    free(e->bytes);
    pcre2_code_free(e->code);
    *e = (Expression){ copy, length, code };
    return code;
}

int32_t mx_match(const uint8_t *expression, size_t length, const uint8_t *text, size_t n,
                 uint64_t start, int64_t *offsets, size_t count) {
    if (length > 16384 || start > n || count < 2 || count > 64) return -1;
    pcre2_code *code = compiled(expression, length);
    if (!code) return -1;
    pcre2_match_context *ctx = pcre2_match_context_create(NULL);
    pcre2_match_data *data = pcre2_match_data_create_from_pattern(code, NULL);
    int status = -2;
    if (ctx && data) {
        pcre2_set_match_limit(ctx, 500000);
        pcre2_set_depth_limit(ctx, 500);
        pcre2_set_heap_limit(ctx, 8192);
        int result = pcre2_match(code, text, n, start, 0, data, ctx);
        if (result == PCRE2_ERROR_NOMATCH) status = 0;
        if (result > 0) {
            PCRE2_SIZE *pairs = pcre2_get_ovector_pointer(data);
            for (size_t i = 0; i < count; ++i) {
                offsets[i] = i < (size_t)result * 2 && pairs[i] != PCRE2_UNSET ? (int64_t)pairs[i] : -1;
            }
            status = 1;
        }
    }
    pcre2_match_data_free(data);
    pcre2_match_context_free(ctx);
    return status;
}

int64_t mx_normalize(const uint8_t *text, size_t n, int32_t fold, uint8_t *out, size_t cap) {
    if (n > PTRDIFF_MAX) return -1;
    utf8proc_uint8_t *bytes = NULL;
    int flags = UTF8PROC_STABLE | UTF8PROC_COMPAT | UTF8PROC_COMPOSE;
    if (fold) flags |= UTF8PROC_CASEFOLD;
    utf8proc_ssize_t len = utf8proc_map(text, (utf8proc_ssize_t)n, &bytes, flags);
    if (len < 0 || !bytes) return -1;
    if ((size_t)len <= cap) memcpy(out, bytes, (size_t)len);
    free(bytes);
    return len;
}
