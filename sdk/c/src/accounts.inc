#include <pwd.h>
#include <grp.h>

// Keep in sync with yarixos_abi::identity. Primary GIDs match UIDs.
#define ACCOUNT(name,id) {name,"x",id,id,name,"/data","/bin/sh"}
static struct passwd accounts[] = {
    ACCOUNT("root",0), ACCOUNT("system",100), ACCOUNT("user",1000), ACCOUNT("nobody",65534)
};
#undef ACCOUNT
#define ACCOUNT_COUNT (sizeof accounts / sizeof accounts[0])
static char *members[][2] = {{"root"},{"system"},{"user"},{"nobody"}};
static struct group groups[] = {
    {"root","x",0,members[0]}, {"system","x",100,members[1]},
    {"user","x",1000,members[2]}, {"nobody","x",65534,members[3]}
};
static unsigned pw_index, gr_index;
void setpwent(void) { pw_index=0; }
void endpwent(void) { setpwent(); }
void setgrent(void) { gr_index=0; }
void endgrent(void) { setgrent(); }
struct passwd *getpwent(void) { return pw_index<ACCOUNT_COUNT ? &accounts[pw_index++] : NULL; }
struct group *getgrent(void) { return gr_index<ACCOUNT_COUNT ? &groups[gr_index++] : NULL; }
struct passwd *getpwuid(uid_t id) {
    for (unsigned i=0;i<ACCOUNT_COUNT;i++) if (accounts[i].pw_uid==id) return &accounts[i];
    return NULL;
}
struct passwd *getpwnam(const char *name) {
    for (unsigned i=0;i<ACCOUNT_COUNT;i++) if (!strcmp(accounts[i].pw_name,name)) return &accounts[i];
    return NULL;
}
struct group *getgrgid(gid_t id) {
    for (unsigned i=0;i<ACCOUNT_COUNT;i++) if (groups[i].gr_gid==id) return &groups[i];
    return NULL;
}
struct group *getgrnam(const char *name) {
    for (unsigned i=0;i<ACCOUNT_COUNT;i++) if (!strcmp(groups[i].gr_name,name)) return &groups[i];
    return NULL;
}
