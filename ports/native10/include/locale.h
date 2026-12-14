#pragma once
struct lconv {
    char *decimal_point;
};
static inline struct lconv *localeconv(void) {
    static struct lconv c = {"."};
    return &c;
}
