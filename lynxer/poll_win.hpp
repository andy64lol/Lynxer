#pragma once

// Cross-platform readiness polling for Lynxer's cooperative async API.
//
// POSIX maps straight to poll(2). Windows uses WSAEventSelect +
// WSAWaitForMultipleEvents, the event-based completion path that underpins
// IOCP-style readiness. This is the first slice of the Windows async I/O work
// tracked in todo.md; a full IOCP completion-port backend is still planned.

#include <cstddef>

#if defined(_WIN32)

#include <winsock2.h>

struct LynxerPollFd {
    int fd;
    short events;
    short revents;
};

constexpr short LYNXER_POLLIN = 1;
constexpr short LYNXER_POLLOUT = 2;

int lynxerPoll(LynxerPollFd* descriptors, std::size_t count, int timeoutMs);

#else

#include <poll.h>

using LynxerPollFd = struct pollfd;
constexpr short LYNXER_POLLIN = POLLIN;
constexpr short LYNXER_POLLOUT = POLLOUT;

inline int lynxerPoll(LynxerPollFd* descriptors, std::size_t count,
                      int timeoutMs) {
    return ::poll(descriptors, static_cast<nfds_t>(count), timeoutMs);
}

#endif
