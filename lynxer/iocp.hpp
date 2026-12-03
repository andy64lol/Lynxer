#pragma once

#include <cstdint>

#if defined(_WIN32)
#include <winsock2.h>
#endif

namespace lynxer {

// Completion-port wrapper used by the Windows async I/O backend. POSIX builds
// compile the same interface as a stub so the runtime has one code path.
class IocpPort {
public:
    IocpPort();
    ~IocpPort();

    IocpPort(const IocpPort&) = delete;
    IocpPort& operator=(const IocpPort&) = delete;

    bool create();
    bool associate(std::uintptr_t handle, std::uintptr_t key);
    bool post(std::uintptr_t key, std::uintptr_t bytes);
    // Returns true when a completion was dequeued; `bytes` receives the
    // transfer count. Timeout is in milliseconds (-1 waits forever).
    bool wait(std::uintptr_t& key, std::uintptr_t& bytes, int timeoutMs);
    void close();

private:
#if defined(_WIN32)
    HANDLE port_ = nullptr;
#else
    std::uintptr_t unused_ = 0;
#endif
};

} // namespace lynxer
