#include <limits.h>
#include <sqlite3.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

int mx_register_rank(sqlite3 *db);

int64_t mx_db_open(const uint8_t *path, size_t n) {
    if (!n || n > INT_MAX || memchr(path, 0, n)) return 0;
    char *s = malloc(n + 1);
    if (!s) return 0;
    memcpy(s, path, n);
    s[n] = 0;
    sqlite3 *db = NULL;
    int flags = SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_NOFOLLOW;
    int err = sqlite3_open_v2(s, &db, flags, NULL);
    free(s);
    if (err != SQLITE_OK || sqlite3_busy_timeout(db, 3000) != SQLITE_OK || mx_register_rank(db) != SQLITE_OK) {
        sqlite3_close(db);
        return 0;
    }
    return (int64_t)(intptr_t)db;
}

void mx_db_close(int64_t db) { sqlite3_close_v2((sqlite3 *)(intptr_t)db); }

int64_t mx_db_error(int64_t db, uint8_t *out, size_t cap) {
    const char *msg = sqlite3_errmsg((sqlite3 *)(intptr_t)db);
    size_t len = strlen(msg);
    if (len > cap) len = cap;
    if (len) memcpy(out, msg, len);
    return (int64_t)len;
}

int64_t mx_prepare(int64_t db, const uint8_t *sql, size_t n) {
    if (!n || n > INT_MAX || memchr(sql, 0, n)) return 0;
    sqlite3_stmt *s = NULL;
    const char *rest;
    if (sqlite3_prepare_v2((sqlite3 *)(intptr_t)db, (const char *)sql, (int)n, &s, &rest) != SQLITE_OK) return 0;
    if (rest != (const char *)sql + n) {
        sqlite3_finalize(s);
        return 0;
    }
    return (int64_t)(intptr_t)s;
}

int32_t mx_bind(int64_t s, uint32_t pos, const uint8_t *p, size_t n) {
    return sqlite3_bind_text64((sqlite3_stmt *)(intptr_t)s, (int)pos, n ? (const char *)p : "", n, SQLITE_TRANSIENT, SQLITE_UTF8);
}

int32_t mx_step(int64_t s) { return sqlite3_step((sqlite3_stmt *)(intptr_t)s); }
void mx_finalize(int64_t s) { sqlite3_finalize((sqlite3_stmt *)(intptr_t)s); }

int64_t mx_column(int64_t stmt, uint32_t i, uint8_t *out, size_t cap) {
    sqlite3_stmt *s = (sqlite3_stmt *)(intptr_t)stmt;
    if (i >= (uint32_t)sqlite3_column_count(s)) return -1;
    const uint8_t *p = sqlite3_column_text(s, (int)i);
    int n = sqlite3_column_bytes(s, (int)i);
    if (n < 0 || (n && !p)) return -1;
    if (n && (size_t)n <= cap) memcpy(out, p, (size_t)n);
    return n;
}

int32_t mx_blob_read(int64_t db, int64_t row, uint32_t start, uint8_t *out, size_t n) {
    if (n > INT_MAX || start > INT_MAX) return -1;
    sqlite3_blob *blob = NULL;
    int err = sqlite3_blob_open((sqlite3 *)(intptr_t)db, "main", "resources", "bytes", row, 0, &blob);
    if (err != SQLITE_OK) return -1;
    int result = sqlite3_blob_read(blob, out, (int)n, (int)start);
    return sqlite3_blob_close(blob) == SQLITE_OK && result == SQLITE_OK ? 0 : -1;
}

int32_t mx_blob_write(int64_t db, int64_t row, uint32_t start, const uint8_t *bytes, size_t n) {
    if (n > INT_MAX || start > INT_MAX) return -1;
    sqlite3_blob *blob = NULL;
    int err = sqlite3_blob_open((sqlite3 *)(intptr_t)db, "main", "resources", "bytes", row, 1, &blob);
    if (err != SQLITE_OK) return -1;
    int result = sqlite3_blob_write(blob, bytes, (int)n, (int)start);
    return sqlite3_blob_close(blob) == SQLITE_OK && result == SQLITE_OK ? 0 : -1;
}
