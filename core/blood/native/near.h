typedef struct {
    int column;
    int64_t offset;
    int64_t cost;
} Location;

static int phrase_positions(const Fts5ExtensionApi *api, Fts5Context *ctx, int phrase, Location *out, int capacity, int *used) {
    Fts5PhraseIter it;
    int column, offset;
    int rc = api->xPhraseFirst(ctx, phrase, &it, &column, &offset);
    if (rc != SQLITE_OK) return rc;
    int count = 0;
    while (column >= 0) {
        if (count >= capacity) return SQLITE_CORRUPT;
        out[count++] = (Location){column, (int64_t)offset - phrase, 0};
        api->xPhraseNext(ctx, &it, &column, &offset);
    }
    *used = count;
    return SQLITE_OK;
}

static int slop_matches(Location *left, int nl, const Location *right, int nr, int64_t slop) {
    int i = 0, j = 0, count = 0;
    while (i < nl && j < nr) {
        if (left[i].column < right[j].column) { i++; continue; }
        if (left[i].column > right[j].column) { j++; continue; }
        int64_t delta = left[i].offset - right[j].offset;
        int64_t cost = left[i].cost + llabs(delta);
        if (cost <= slop) {
            while (i + 1 < nl && left[i + 1].column == right[j].column && left[i + 1].offset <= right[j].offset) {
                i++;
                int64_t next = left[i].cost + right[j].offset - left[i].offset;
                if (next < cost) cost = next;
            }
            left[count++] = (Location){right[j].column, right[j].offset, cost};
            i++;
            j++;
        } else if (delta < 0) {
            i++;
        } else {
            j++;
        }
    }
    return count;
}

static int proximity_score(const Fts5ExtensionApi *api, Fts5Context *ctx, Query *q, int matches, sqlite3_value **args, float *score) {
    *score = 0;
    if (!matches) return SQLITE_OK;
    Location *positions = calloc(matches, 2 * sizeof(Location));
    if (!positions) return SQLITE_NOMEM;
    Location *right = positions + matches;
    int n = 0;
    int rc = phrase_positions(api, ctx, 0, positions, matches, &n);
    int64_t slop = sqlite3_value_int64(args[0]);
    for (int p = 1; p < q->phrases && rc == SQLITE_OK && n > 0; p++) {
        int other = 0;
        rc = phrase_positions(api, ctx, p, right, matches, &other);
        if (rc == SQLITE_OK) n = slop_matches(positions, n, right, other, slop);
    }
    if (rc == SQLITE_OK) {
        for (int i = 0; i < n;) {
            int first = i;
            int c = positions[i].column;
            while (i < n && positions[i].column == c) i++;
            float weight = 0;
            for (int p = 0; p < q->phrases; p++) weight += q->terms[(size_t)p * q->columns + c].weight;
            float frequency = (float)(i - first);
            float boost = (float)sqlite3_value_double(args[c + 1]);
            *score += weight * boost * (frequency / (frequency + q->fields[c].norm));
        }
    }
    free(positions);
    return rc;
}
