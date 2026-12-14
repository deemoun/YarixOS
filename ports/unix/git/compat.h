#include <stdint.h>
#define PATH_MAX 4096
#define _NETINET_IN_H
#define ntohl __builtin_bswap32
#define htonl __builtin_bswap32
#define ntohs __builtin_bswap16
#define htons __builtin_bswap16
int atexit(void (*)(void));
