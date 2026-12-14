#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <ctype.h>
#include "lua.h"
#include "lauxlib.h"
#include "lualib.h"

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "usage: lua script.lua | -e CODE | -v\n");
        return 2;
    }
    if (!strcmp(argv[1], "-v")) {
        puts(LUA_COPYRIGHT);
        return 0;
    }
    lua_State *L = luaL_newstate();
    if (!L)
        return 1;
    const luaL_Reg libs[] = {{"_G", luaopen_base},
                             {"coroutine", luaopen_coroutine},
                             {"math", luaopen_math},
                             {"table", luaopen_table},
                             {"string", luaopen_string},
                             {"utf8", luaopen_utf8},
                             {NULL, NULL}};
    for (const luaL_Reg *r = libs; r->name; r++) {
        luaL_requiref(L, r->name, r->func, 1);
        lua_pop(L, 1);
    }
    lua_newtable(L);
    for (int i = 1; i < argc; i++) {
        lua_pushstring(L, argv[i]);
        lua_rawseti(L, -2, i - 1);
    }
    lua_setglobal(L, "arg");
    int rc = !strcmp(argv[1], "-e") ? luaL_loadstring(L, argc > 2 ? argv[2] : "")
                                    : luaL_loadfile(L, argv[1]);
    if (!rc)
        rc = lua_pcall(L, 0, 0, 0);
    if (rc)
        fprintf(stderr, "lua: %s\n", lua_tostring(L, -1));
    lua_close(L);
    return rc != 0;
}
