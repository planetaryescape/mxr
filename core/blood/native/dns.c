#include <arpa/nameser.h>
#include <libpsl.h>
#include <resolv.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

uint64_t mx_domain(const uint8_t *domain, size_t length, uint8_t *out, size_t cap) {
    char host[256];
    if (!length || length >= sizeof(host) || memchr(domain, 0, length)) return 0;
    memcpy(host, domain, length);
    host[length] = 0;
    const char *result = psl_registrable_domain(psl_builtin(), host);
    if (!result || strlen(result) > cap) return 0;
    memcpy(out, result, strlen(result));
    return strlen(result);
}

uint64_t mx_dns(const uint8_t *name, size_t length, int32_t service, uint8_t *out, size_t cap) {
    char host[256];
    if (!length || length >= sizeof(host) || memchr(name, 0, length)) return 0;
    memcpy(host, name, length);
    host[length] = 0;
    struct __res_state resolver = {0};
    if (res_ninit(&resolver) != 0) return 0;
    resolver.retrans = 2;
    resolver.retry = 1;
    unsigned char reply[65536];
    int type = service ? ns_t_srv : ns_t_mx;
    int size = res_nquery(&resolver, host, ns_c_in, type, reply, sizeof(reply));
#ifdef __APPLE__
    res_ndestroy(&resolver);
#else
    res_nclose(&resolver);
#endif
    ns_msg msg;
    if (size <= 0 || size > (int)sizeof(reply) || ns_initparse(reply, size, &msg) < 0) return 0;
    size_t used = 0;
    int offset = service ? 6 : 2;
    for (int i = 0; i < ns_msg_count(msg, ns_s_an); i++) {
        ns_rr rr;
        if (ns_parserr(&msg, ns_s_an, i, &rr) < 0 || ns_rr_type(rr) != type || ns_rr_rdlen(rr) <= offset) continue;
        const unsigned char *data = ns_rr_rdata(rr);
        int n = dn_expand(reply, reply + size, data + offset, host, sizeof(host));
        if (n < 0 || n > ns_rr_rdlen(rr) - offset || !*host || strpbrk(host, "\r\n\t ")) continue;
        unsigned priority = ns_get16(data);
        unsigned weight = service ? ns_get16(data + 2) : 0;
        unsigned port = service ? ns_get16(data + 4) : 0;
        int wrote = snprintf((char *)out + used, cap - used, "%u %u %u %s\n", priority, weight, port, host);
        if (wrote < 0 || (size_t)wrote >= cap - used) break;
        used += (size_t)wrote;
    }
    return used;
}
