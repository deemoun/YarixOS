#pragma once
typedef struct yarix_dir DIR;
#define DT_UNKNOWN 0
#define DT_CHR 2
#define DT_DIR 4
#define DT_REG 8
#define DT_LNK 10
struct dirent {
    unsigned char d_type;
    char d_name[256];
};
#ifdef __cplusplus
extern "C" {
#endif
DIR *opendir(const char *path);
struct dirent *readdir(DIR *dir);
void rewinddir(DIR *);
int closedir(DIR *dir);
#ifdef __cplusplus
}
#endif
