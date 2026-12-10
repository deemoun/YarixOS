// libcxxrt probes these weak symbols to select its single-thread mode.
#pragma once
typedef unsigned pthread_key_t;
typedef unsigned pthread_once_t;
#define PTHREAD_ONCE_INIT 0
extern "C" {
int pthread_once(pthread_once_t *, void (*)(void));
int pthread_key_create(pthread_key_t *, void (*)(void *));
int pthread_setspecific(pthread_key_t, const void *);
void *pthread_getspecific(pthread_key_t);
}
