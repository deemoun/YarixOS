// Compile with sdk/c/cc and the target libc++, libc++abi and unwind archives.
#include <string>
#include <vector>

namespace {
struct Marker {
    unsigned &destroyed;
    ~Marker() { ++destroyed; }
};
struct Fault {
    std::string message;
};

[[gnu::noinline]] void grow_and_throw(unsigned count, unsigned &destroyed) {
    Marker marker{destroyed};
    std::vector<std::string> values;
    while (values.size() < count) {
        values.emplace_back("YarixOS DOSBox C++ guest runtime smoke test");
    }
    throw Fault{values.back()};
}
}

extern "C" int check_cxx_runtime(int argc) {
    unsigned count = 32 + static_cast<unsigned>(argc);
    unsigned destroyed = 0;
    try {
        grow_and_throw(count, destroyed);
    } catch (const Fault &fault) {
        return destroyed == 1 && fault.message == "YarixOS DOSBox C++ guest runtime smoke test" ? 0 : 1;
    }
    return 1;
}
