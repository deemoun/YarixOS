#pragma once
#include_next <limits.h>
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
#define MQ_PRIO_MAX 32768
#define AIO_MAX 128
#define AIO_LISTIO_MAX 128
#define AIO_PRIO_DELTA_MAX 0
#define TIMER_MAX 32
#ifndef NAME_MAX
#define NAME_MAX 255
#endif
