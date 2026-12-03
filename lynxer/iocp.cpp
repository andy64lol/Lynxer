#include "iocp.hpp"

#include <chrono>

#if defined(_WIN32)

namespace lynxer {

IocpPort::IocpPort() = default;

IocpPort::~IocpPort() { close(); }

bool IocpPort::create() {
    if (port_ != nullptr) {
        return true;
    }
    port_ = ::CreateIoCompletionPort(INVALID_HANDLE_VALUE, nullptr, 0, 0);
    return port_ != nullptr;
}

bool IocpPort::associate(std::uintptr_t handle, std::uintptr_t key) {
    if (port_ == nullptr) {
        return false;
    }
    return ::CreateIoCompletionPort(
               reinterpret_cast<HANDLE>(handle), port_,
               static_cast<ULONG_PTR>(key), 0) == port_;
}

bool IocpPort::post(std::uintptr_t key, std::uintptr_t bytes) {
    if (port_ == nullptr) {
        return false;
    }
    return ::PostQueuedCompletionStatus(
               port_, static_cast<DWORD>(bytes),
               static_cast<ULONG_PTR>(key), nullptr) != 0;
}

bool IocpPort::wait(std::uintptr_t& key, std::uintptr_t& bytes, int timeoutMs) {
    if (port_ == nullptr) {
        return false;
    }
    DWORD transferred = 0;
    ULONG_PTR completionKey = 0;
    LPOVERLAPPED overlapped = nullptr;
    const DWORD wait = timeoutMs < 0 ? INFINITE
                                     : static_cast<DWORD>(timeoutMs);
    const BOOL ok = ::GetQueuedCompletionStatus(
        port_, &transferred, &completionKey, &overlapped, wait);
    if (!ok && overlapped == nullptr) {
        return false; // timeout or port closed
    }
    key = static_cast<std::uintptr_t>(completionKey);
    bytes = static_cast<std::uintptr_t>(transferred);
    return true;
}

void IocpPort::close() {
    if (port_ != nullptr) {
        ::CloseHandle(port_);
        port_ = nullptr;
    }
}

} // namespace lynxer

#else

// POSIX keeps a stub so the interface compiles everywhere; epoll/poll remains
// the readiness path there.
namespace lynxer {

IocpPort::IocpPort() = default;
IocpPort::~IocpPort() = default;
bool IocpPort::create() { return false; }
bool IocpPort::associate(std::uintptr_t, std::uintptr_t) { return false; }
bool IocpPort::post(std::uintptr_t, std::uintptr_t) { return false; }
bool IocpPort::wait(std::uintptr_t&, std::uintptr_t&, int) { return false; }
void IocpPort::close() {}

} // namespace lynxer

#endif
