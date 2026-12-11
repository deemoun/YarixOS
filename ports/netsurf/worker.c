#include <dom/dom.h>
#include <dom/walk.h>
#include "bindings/hubbub/parser.h"
#include <unistd.h>
#include <string.h>

static unsigned char buffer[8192];
static size_t used;
static int failed;

static void flush(void) {
    for (size_t n = 0; n < used && !failed;) {
        ssize_t count = write(1, buffer + n, used - n);
        if (count <= 0) failed = 1;
        else n += count;
    }
    used = 0;
}
static void emit(const void *data, size_t len) {
    const unsigned char *p = data;
    while (len && !failed) {
        size_t part = sizeof(buffer) - used;
        if (part > len) part = len;
        memcpy(buffer + used, p, part);
        used += part;
        if (used == sizeof(buffer)) flush();
        p += part;
        len -= part;
    }
}
static void field(dom_string *s) {
    uint32_t len = s ? dom_string_byte_length(s) : 0;
    emit(&len, sizeof(len));
    if (len) emit(dom_string_data(s), len);
}
static enum dom_walk_cmd visit(enum dom_walk_stage stage, dom_node_type type, dom_node *node, void *ctx) {
    dom_string *s = NULL;
    if (type == DOM_TEXT_NODE && stage == DOM_WALK_STAGE_ENTER) {
        if (dom_node_get_node_value(node, &s)) goto error;
        emit("T", 1);
        field(s);
        dom_string_unref(s);
    } else if (type == DOM_ELEMENT_NODE) {
        if (dom_node_get_node_name(node, &s)) goto error;
        emit(stage == DOM_WALK_STAGE_ENTER ? "S" : "E", 1);
        field(s);
        dom_string_unref(s);
        if (stage == DOM_WALK_STAGE_ENTER) {
            dom_namednodemap *attrs = NULL;
            uint32_t count = 0;
            if (dom_node_get_attributes(node, &attrs)) goto error;
            if (attrs && dom_namednodemap_get_length(attrs, &count)) goto error;
            emit(&count, sizeof(count));
            for (uint32_t i = 0; i < count; ++i) {
                dom_node *attr = NULL;
                if (dom_namednodemap_item(attrs, i, &attr) || !attr) goto error;
                if (dom_node_get_node_name(attr, &s)) goto error;
                field(s);
                dom_string_unref(s);
                if (dom_node_get_node_value(attr, &s)) goto error;
                field(s);
                dom_string_unref(s);
                dom_node_unref(attr);
            }
            if (attrs) dom_namednodemap_unref(attrs);
        }
    }
    return failed ? DOM_WALK_CMD_ABORT : DOM_WALK_CMD_CONTINUE;
error:
    failed = 1;
    return DOM_WALK_CMD_ABORT;
}
int parse_document(void) {
    dom_document *doc = NULL;
    dom_hubbub_parser *parser = NULL;
    dom_hubbub_parser_params options = { .enc = "UTF-8", .fix_enc = true };
    if (dom_hubbub_parser_create(&options, &parser, &doc)) return 1;
    unsigned char input[4096];
    ssize_t len;
    while ((len = read(0, input, sizeof(input))) > 0)
        if (dom_hubbub_parser_parse_chunk(parser, input, len)) return 1;
    if (len < 0 || dom_hubbub_parser_completed(parser)) return 1;
    dom_hubbub_parser_destroy(parser);
    if (libdom_treewalk(DOM_WALK_ENABLE_ALL, visit, (dom_node *)doc, NULL)) return 1;
    emit("Z", 1);
    flush();
    return failed;
}
