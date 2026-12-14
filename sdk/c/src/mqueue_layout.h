#pragma once
#include <stdint.h>
#define MQ_SLOTS 128
#define MQ_BYTES 8192
struct queue {
    unsigned capacity, size;
    uint32_t owner, generation, lock, changed;
    uint32_t readers[64];
    uint64_t serial, published[MQ_SLOTS];
    unsigned count, priority[MQ_SLOTS], length[MQ_SLOTS];
    char data[];
};
