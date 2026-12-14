#include <algorithm>
#include <pthread.h>
#include <cstdio>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>
#include <sys/stat.h>
#include <unistd.h>
#ifdef TEST_DSO
#include <dlfcn.h>
extern "C" int score(int);
static int before_main = score(20);
#endif

static int destroyed;
struct Local {
    int value = 7;
    ~Local() { ++destroyed; }
};
static thread_local Local local;
static void *run_local(void *arg) {
    if (local.value != 7) return nullptr;
    local.value = 99;
    return arg;
}

static int live;
struct Base {
    Base() { ++live; }
    virtual ~Base() { --live; }
};
struct Child : Base {};
static Child global;
int main() {
    if (live != 1) return 1;
    pthread_t worker;
    void *result = nullptr;
    local.value = 17;
    if (pthread_create(&worker, nullptr, run_local, &worker) ||
        pthread_join(worker, &result) || result != &worker ||
        local.value != 17 || destroyed != 1) return 9;
    try {
        std::unique_ptr<Base> obj = std::make_unique<Child>();
        Base *ptr = obj.get();
        if (!dynamic_cast<Child*>(ptr) || typeid(*ptr) != typeid(Child)) return 2;
        std::vector<std::string> words{"Yarix", "C++"};
        std::sort(words.begin(),words.end());
        throw std::runtime_error(words.front());
    } catch (const std::exception& e) {
        if (std::string(e.what())!="C++" || live!=1) return 3;
    }
    char path[]="/data/checkXXXXXX";
    auto old=umask(0);
    int fd=mkstemp(path);
    umask(old);
    struct stat st{};
    if(fd<0 || fstat(fd,&st) || (st.st_mode&0777)!=0600 || close(fd) || unlink(path))return 4;
#ifdef TEST_DSO
    if(before_main!=42 || score(3)!=8) return 5;
    void *h=dlopen("libscore.so.1",RTLD_NOW);
    if(!h) return 6;
    auto f=reinterpret_cast<int(*)(int)>(dlsym(h,"units"));
    if(!f || f(9)!=18 || dlsym(h,"missing") || !dlerror() || dlerror())return 7;
    if(dlclose(h) || score(4)!=10 || dlopen("../libscore.so.1",RTLD_NOW))return 8;
    puts("DSO PASS");
#endif
    puts("CXX PASS");
}
