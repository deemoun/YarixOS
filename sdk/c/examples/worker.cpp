#include <pthread.h>
#include <stdio.h>

extern "C" int main(int, char **) {
    int value = 6;
    pthread_t worker;
    auto square = [](void *ptr) -> void * {
        int &number = *static_cast<int *>(ptr);
        number *= number;
        return ptr;
    };
    if (pthread_create(&worker, nullptr, square, &value)) return 1;
    if (pthread_join(worker, nullptr)) return 2;
    printf("C++ worker result %d\n", value);
    return value == 36 ? 0 : 3;
}
