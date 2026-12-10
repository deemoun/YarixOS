include(Platform/Generic)
# Qt uses CMake's UNIX flag to select its fd-based file engine, thread
# backend and event dispatcher. YarixOS links static ELF executables.
set(UNIX 1)
