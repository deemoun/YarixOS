#include <stdio.h>
#include <new>

static int live;
struct Object {
    Object() { ++live; }
    ~Object() { --live; }
};
static Object global;

int main() {
    if (live != 1) return 1;
    Object *allocated = new Object;
    if (live != 2) return 2;
    delete allocated;
    try {
        Object local;
        throw 17;
    } catch (int value) {
        if (value != 17 || live != 1) return 3;
    }
    puts("qt runtime passed");
    return 0;
}
