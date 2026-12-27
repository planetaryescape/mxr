#include <math.h>
#include <sqlite3.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct {
    float mean;
    float norm;
} Field;

typedef struct {
    sqlite3_int64 documents;
    int frequency;
    float weight;
} Word;

typedef struct {
    int columns;
    int phrases;
    Field *fields;
    Word *terms;
} Query;

static void release_query(void *data) {
    Query *q = data;
    free(q->terms);
    free(q->fields);
    free(q);
}

static int observe_term(const Fts5ExtensionApi *api, Fts5Context *ctx, void *data) {
    Word *terms = data;
    Fts5PhraseIter it;
    int column;
    int rc = api->xPhraseFirstColumn(ctx, 0, &it, &column);
    if (rc != SQLITE_OK) return rc;
    while (column >= 0) {
        terms[column].documents++;
        api->xPhraseNextColumn(ctx, &it, &column);
    }
    return SQLITE_OK;
}

static int initialize_query(const Fts5ExtensionApi *api, Fts5Context *ctx, Query *q) {
    sqlite3_int64 total;
    int rc = api->xRowCount(ctx, &total);
    if (rc != SQLITE_OK) return rc;
    q->columns = api->xColumnCount(ctx);
    q->phrases = api->xPhraseCount(ctx);
    if (total <= 0 || q->columns <= 0 || q->phrases <= 0) return SQLITE_ERROR;
    q->fields = calloc(q->columns, sizeof(Field));
    q->terms = calloc(q->phrases, sizeof(Word) * q->columns);
    if (!q->fields || !q->terms) return SQLITE_NOMEM;
    for (int c = 0; c < q->columns; c++) {
        sqlite3_int64 tokens;
        rc = api->xColumnTotalSize(ctx, c, &tokens);
        if (rc != SQLITE_OK) return rc;
        q->fields[c].mean = (float)tokens / total;
    }
    for (int p = 0; p < q->phrases; p++) {
        Word *base = q->terms + (size_t)p * q->columns;
        rc = api->xQueryPhrase(ctx, p, base, observe_term);
        if (rc != SQLITE_OK) return rc;
        for (int c = 0; c < q->columns; c++) {
            sqlite3_int64 n = base[c].documents;
            base[c].weight = 2.2f * logf(1.0f + ((float)(total - n) + 0.5f) / ((float)n + 0.5f));
        }
    }
    return SQLITE_OK;
}

static int field_length(int length) {
    if (length <= 40) return length;
    unsigned n = (unsigned)length - 24;
    unsigned shift = 0;
    while ((n >> shift) >= 16) shift++;
    return (int)(((n >> shift) << shift) + 24);
}

#include "near.h"

static int field_score(const Fts5ExtensionApi *api, Fts5Context *ctx, int argc, sqlite3_value **args, float *result) {
    Query *q = api->xGetAuxdata(ctx, 0);
    int rc;
    if (!q) {
        q = calloc(1, sizeof(Query));
        if (!q) return SQLITE_NOMEM;
        rc = initialize_query(api, ctx, q);
        if (rc != SQLITE_OK) {
            release_query(q);
            return rc;
        }
        rc = api->xSetAuxdata(ctx, q, release_query);
        if (rc != SQLITE_OK) return rc;
    }
    if (q->columns != argc && 2 * q->columns != argc && q->columns + 1 != argc) return SQLITE_MISMATCH;
    for (int c = 0; c < q->columns; c++) {
        int length;
        rc = api->xColumnSize(ctx, c, &length);
        if (rc != SQLITE_OK) return rc;
        float mean = q->fields[c].mean;
        q->fields[c].norm = mean > 0 ? 1.2f * (0.25f + 0.75f * field_length(length) / mean) : 0;
    }
    int matches;
    rc = api->xInstCount(ctx, &matches);
    if (rc != SQLITE_OK) return rc;
    if (argc == q->columns + 1) return proximity_score(api, ctx, q, matches, args, result);
    for (int i = 0; i < matches; i++) {
        int phrase, column, offset;
        rc = api->xInst(ctx, i, &phrase, &column, &offset);
        if (rc != SQLITE_OK) return rc;
        q->terms[(size_t)phrase * q->columns + column].frequency++;
    }
    float sum = 0;
    for (int p = 0; p < q->phrases; p++) {
        float subtotal = 0;
        Word *base = q->terms + (size_t)p * q->columns;
        for (int c = 0; c < q->columns; c++) {
            float n = base[c].frequency;
            if (!n) continue;
            base[c].frequency = 0;
            float boost = (float)sqlite3_value_double(args[c]);
            float weight = argc == q->columns ? base[c].weight : (float)sqlite3_value_double(args[c + q->columns]);
            subtotal += boost * weight * (n / (n + q->fields[c].norm));
        }
        sum += subtotal;
    }
    *result = sum;
    return SQLITE_OK;
}

static void field_bm25(const Fts5ExtensionApi *api, Fts5Context *ctx, sqlite3_context *output, int argc, sqlite3_value **args) {
    float score = 0;
    int rc = field_score(api, ctx, argc, args, &score);
    if (rc == SQLITE_OK) sqlite3_result_double(output, score);
    else sqlite3_result_error_code(output, rc);
}

int mx_register_rank(sqlite3 *db) {
    fts5_api *fts = NULL;
    sqlite3_stmt *statement = NULL;
    int rc = sqlite3_prepare_v2(db, "SELECT fts5(?1)", -1, &statement, NULL);
    if (rc != SQLITE_OK) return rc;
    rc = sqlite3_bind_pointer(statement, 1, &fts, "fts5_api_ptr", NULL);
    if (rc == SQLITE_OK) rc = sqlite3_step(statement);
    sqlite3_finalize(statement);
    if (rc != SQLITE_ROW || !fts) return SQLITE_ERROR;
    rc = fts->xCreateFunction(fts, "field_bm25", NULL, field_bm25, NULL);
    if (rc != SQLITE_OK) return rc;
    return fts->xCreateFunction(fts, "field_near", NULL, field_bm25, NULL);
}
