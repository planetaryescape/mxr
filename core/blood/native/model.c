#include <stdint.h>
#include <string.h>

#ifdef __APPLE__
#define MX_DATA ".section __TEXT,__const\n"
#define MX_SYM "_"
#else
#define MX_DATA ".section .rodata\n"
#define MX_SYM ""
#endif

#define MODEL(name, file, size) \
    __asm__(MX_DATA MX_SYM #name ":\n.incbin \"" MX_PACKAGES "/" file "\"\n" \
            ".if (. - " MX_SYM #name ") != " #size "\n.error \"wrong size for " #name "\"\n.endif\n.text\n"); \
    extern const int8_t name[size]

MODEL(mx_words, "mail-judge/src/words.bin", 655360);
MODEL(mx_kinds, "mail-parcels/src/kinds.bin", 163840);
MODEL(mx_stages, "mail-parcels/src/stages.bin", 327680);
MODEL(mx_numbers, "mail-parcels/src/numbers.bin", 65536);
MODEL(mx_times, "mail-parcels/src/times.bin", 32768);
MODEL(mx_codes, "mail-codes/src/signs.bin", 65536);

__asm__(MX_DATA MX_SYM "mx_keymap_data:\n.incbin \"" MX_PACKAGES "/../core/keymap/keymap.toml\"\n.byte 0\n.text\n");
extern const char mx_keymap_data[];

__asm__(MX_DATA MX_SYM "mx_catalog_data:\n.incbin \"" MX_PACKAGES "/../core/blood/commands.jsonl\"\n.byte 0\n.text\n");
extern const char mx_catalog_data[];

__asm__(MX_DATA MX_SYM "mx_mcp_data:\n.incbin \"" MX_PACKAGES "/../core/blood/mcp_tools.jsonl\"\n.byte 0\n.text\n");
extern const char mx_mcp_data[];

uint64_t mx_mcp_tools(uint8_t *out, uint64_t capacity) {
    size_t n = strlen(mx_mcp_data);
    if (n <= capacity) memcpy(out, mx_mcp_data, n);
    return n;
}

uint64_t mx_catalog(uint8_t *out, uint64_t capacity) {
    size_t n = strlen(mx_catalog_data);
    if (n <= capacity) memcpy(out, mx_catalog_data, n);
    return n;
}

uint64_t mx_keymap(uint8_t *out, uint64_t capacity) {
    size_t n = strlen(mx_keymap_data);
    if (n <= capacity) memcpy(out, mx_keymap_data, n);
    return n;
}

uint64_t mx_word_weights(uint32_t bucket) {
    const uint8_t *start = (const uint8_t *)mx_words + (bucket % 131072) * 5;
    return (uint64_t)start[0] | ((uint64_t)start[1] << 8) | ((uint64_t)start[2] << 16)
        | ((uint64_t)start[3] << 24) | ((uint64_t)start[4] << 32);
}

int32_t mx_weight(uint32_t table, uint32_t index) {
    switch (table) {
        case 1: return index < sizeof(mx_kinds) ? mx_kinds[index] : 0;
        case 2: return index < sizeof(mx_stages) ? mx_stages[index] : 0;
        case 3: return index < sizeof(mx_numbers) ? mx_numbers[index] : 0;
        case 4: return index < sizeof(mx_times) ? mx_times[index] : 0;
        case 5: return index < sizeof(mx_codes) ? mx_codes[index] : 0;
        default: return 0;
    }
}
