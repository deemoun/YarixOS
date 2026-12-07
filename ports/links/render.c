/* YarixOS adapter for the Links text formatter. One document per worker. */
#include "links.h"

int bookmarks_codepage;
int dmp = 1, page_size = 4096;
unsigned char *errfile;
int errline;

void fatal_exit(const char *message, ...) { fprintf(stderr, "links: %s\n", message); exit(1); }
void int_error(const char *message, ...) { fprintf(stderr, "links: %s\n", message); exit(1); }
/* Track live allocations across table layout and charset conversions. */
typedef union { max_align_t alignment; size_t size; } Block;
static size_t used;
static const size_t budget = 32u << 20;

void mem_free(void *p) {
    if (!p || p == DUMMY) return;
    Block *block = (Block *)p - 1;
    used -= block->size;
    free(block);
}
void *mem_realloc_(void *p, size_t n, int mayfail) {
    if (!n) { mem_free(p); return DUMMY; }
    Block *old = p && p != DUMMY ? (Block *)p - 1 : NULL;
    size_t retained = used - (old ? old->size : 0);
    if (n <= budget - retained && sizeof(Block) <= budget - retained - n) {
        size_t bytes = sizeof(Block) + n;
        Block *next = realloc(old, bytes);
        if (next) {
            next->size = bytes;
            used = retained + bytes;
            return next + 1;
        }
    }
    if (mayfail) return NULL;
    fatal_exit("document exceeds renderer memory budget");
}
void *mem_alloc_(size_t n, int mayfail) { return mem_realloc_(NULL, n, mayfail); }
void *mem_calloc_(size_t n, int mayfail) {
    void *p = mem_alloc_(n, mayfail);
    if (n && p) memset(p, 0, n);
    return p;
}


int is_proxy_url(unsigned char *s) { return !casecmp(s, cast_uchar "proxy://", 8); }
unsigned char *get_content_type(unsigned char *head, unsigned char *url) { (void)head; (void)url; return NULL; }
int known_image_type(unsigned char *s) { (void)s; return 0; }
void selected_item(struct terminal *t, void *item, void *session) { (void)t; (void)item; (void)session; }
/* The parent navigates by link number and does not need Links' per-line hit-test index. */
void sort_links(struct f_data *f) { (void)f; }

int atoi(const char *s) { return (int)strtol(s, NULL, 10); }
size_t strlen(const char *s) { const char *p = s; while (*p) p++; return p - s; }
char *strchr(const char *s, int c) {
    do { if (*s == (char)c) return (char *)s; } while (*s++);
    return NULL;
}
char *strrchr(const char *s, int c) {
    const char *last = NULL;
    do { if (*s == (char)c) last = s; } while (*s++);
    return (char *)last;
}
char *strcat(char *dst, const char *src) { strcpy(dst + strlen(dst), src); return dst; }
char *strstr(const char *s, const char *needle) {
    size_t n = strlen(needle);
    if (!n) return (char *)s;
    while (*s) { if (!strncmp(s, needle, n)) return (char *)s; s++; }
    return NULL;
}
size_t strcspn(const char *s, const char *reject) {
    size_t i = 0; while (s[i] && !strchr(reject, s[i])) i++; return i;
}
void *memchr(const void *p, int c, size_t n) {
    const unsigned char *s = p;
    for (size_t i = 0; i < n; i++) if (s[i] == (unsigned char)c) return (void *)&s[i];
    return NULL;
}
void *memrchr(const void *p, int c, size_t n) {
    const unsigned char *s = p;
    while (n) { if (s[--n] == (unsigned char)c) return (void *)&s[n]; } return NULL;
}

int render_main(int argc, char **argv) {
    if (argc != 3 && (argc != 4 || strcmp(argv[3], "--controls"))) return 2;
    long width = strtol(argv[2], NULL, 10);
    if (width < 10 || width > 240) return 2;
    unsigned char *src = mem_alloc(4096);
    size_t size = 0, cap = 4096;
    for (;;) {
        if (size == cap) {
            if (cap >= (1u << 21)) return 1;
            cap *= 2;
            src = mem_realloc(src, cap);
        }
        ssize_t n = read(0, src + size, cap - size);
        if (!n) break;
        if (n < 0) return 1;
        size += n;
    }
    src[size] = 0;
    init_charset();
    struct document_options options = {0};
    options.xw = width;
    options.yw = 24;
    options.cp = options.assume_cp = utf8_table;
    options.tables = options.num_links = options.break_long_lines = 1;
    options.framename = cast_uchar "";
    struct f_data *doc = init_formatted(&options);
    struct cache_entry *ce = mem_calloc(sizeof(*ce) + strlen(argv[1]));
    strcpy(cast_char ce->url, argv[1]);
    really_format_html(ce, src, src + size, doc, 0);
    /* NUL separates rendered UTF-8 from (number, URL, rendered label) triples. */
    for (int y = 0; y < doc->y; y++) {
        for (int x = 0; x < doc->data[y].l; x++) {
            unsigned c; unsigned char at;
            get_char_attr(doc, x, y, &c, &at);
            if (at & ATTR_FRAME) c = (c == 179 || c == 186) ? '|' : '-';
            if (c < 32 || (c >= 127 && c < 160)) c = ' ';
            fputs(cast_const_char encode_utf_8(c), stdout);
        }
        putc('\n', stdout);
    }
    putc(0, stdout);
    for (int i = 0; i < doc->nlinks; i++) {
        struct link *l = &doc->links[i];
        if (l->type != L_LINK || !l->where) continue;
        printf("%d", l->num);
        putc(0, stdout);
        fputs(cast_const_char l->where, stdout);
        putc(0, stdout);
        int previous_y = -1;
        for (int j = 0; j < l->n; j++) {
            int x = l->pos[j].x, y = l->pos[j].y;
            if (y < 0 || y >= doc->y || x < 0 || x >= doc->data[y].l) continue;
            if (previous_y >= 0 && previous_y != y) putc(' ', stdout);
            previous_y = y;
            unsigned c; unsigned char attr;
            get_char_attr(doc, x, y, &c, &attr);
            if (c < 32 || (c >= 127 && c < 160)) c = ' ';
            fputs(cast_const_char encode_utf_8(c), stdout);
        }
        putc(0, stdout);
    }
    if (argc == 4) {
        /* An empty link number marks the start of the form control records. */
        putc(0, stdout);
        struct form_control *fc;
        struct list_head *lfc;
        foreach(struct form_control, fc, lfc, doc->forms) {
            printf("%d %d %d %d %d %d %d", fc->form_num, fc->position, fc->type,
                   fc->method, fc->ro, fc->default_state, fc->maxlength);
            putc(0, stdout);
            if (fc->action) fputs(cast_const_char fc->action, stdout);
            putc(0, stdout);
            if (fc->name) fputs(cast_const_char fc->name, stdout);
            putc(0, stdout);
            unsigned char *value = fc->default_value;
            if (fc->type == FC_SELECT && fc->default_state >= 0 && fc->default_state < fc->nvalues)
                value = fc->values[fc->default_state];
            if (value) fputs(cast_const_char value, stdout);
            putc(0, stdout);
        }
    }
    return fflush(stdout) != 0;
}
