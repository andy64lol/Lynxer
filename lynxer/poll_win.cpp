#include "poll_win.hpp"

#if defined(_WIN32)

#include <vector>

namespace {

long networkEventsFor(short events) {
    long mask = 0;
    if (events & LYNXER_POLLIN) {
        mask |= FD_READ | FD_ACCEPT | FD_CLOSE;
    }
    if (events & LYNXER_POLLOUT) {
        mask |= FD_WRITE | FD_CONNECT;
    }
    return mask;
}

} // namespace

int lynxerPoll(LynxerPollFd* descriptors, std::size_t count, int timeoutMs) {
    if (count == 0) {
        if (timeoutMs > 0) {
            ::Sleep(static_cast<DWORD>(timeoutMs));
        }
        return 0;
    }

    std::vector<WSAEVENT> events;
    events.reserve(count);
    std::vector<long> masks;
    masks.reserve(count);

    for (std::size_t index = 0; index < count; ++index) {
        descriptors[index].revents = 0;
        WSAEVENT event = ::WSACreateEvent();
        const SOCKET socket = static_cast<SOCKET>(descriptors[index].fd);
        const long mask = networkEventsFor(descriptors[index].events);
        if (event == WSA_INVALID_EVENT ||
            ::WSAEventSelect(socket, event, mask) == SOCKET_ERROR) {
            // A bad descriptor is reported as a readable/writable error the
            // same way poll(2) reports POLLNVAL; the caller sees a non-zero
            // revents bit and can close the resource.
            descriptors[index].revents = LYNXER_POLLIN | LYNXER_POLLOUT;
            events.push_back(WSA_INVALID_EVENT);
            masks.push_back(0);
            continue;
        }
        events.push_back(event);
        masks.push_back(mask);
    }

    const DWORD waitMs = timeoutMs < 0 ? INFINITE
                                       : static_cast<DWORD>(timeoutMs);
    const DWORD signaled =
        ::WSAWaitForMultipleEvents(static_cast<DWORD>(events.size()),
                                   events.data(), FALSE, waitMs, FALSE);

    int ready = 0;
    if (signaled == WSA_WAIT_TIMEOUT) {
        // Still collect events that were signaled just as the timeout fired.
    } else if (signaled >= WSA_WAIT_EVENT_0 &&
               signaled < WSA_WAIT_EVENT_0 + events.size()) {
        const std::size_t first = signaled - WSA_WAIT_EVENT_0;
        for (DWORD offset = 0; offset + first < events.size(); ++offset) {
            const std::size_t index = first + offset;
            if (events[index] == WSA_INVALID_EVENT) {
                ++ready;
                continue;
            }
            const DWORD next = ::WSAWaitForMultipleEvents(
                1, &events[index], FALSE, 0, FALSE);
            if (next != WSA_WAIT_EVENT_0) {
                continue;
            }
            WSANETWORKEVENTS network{};
            if (::WSAEnumNetworkEvents(static_cast<SOCKET>(descriptors[index].fd),
                                       events[index], &network) == 0) {
                if (network.lNetworkEvents &
                    (FD_READ | FD_ACCEPT | FD_CLOSE)) {
                    descriptors[index].revents |= LYNXER_POLLIN;
                }
                if (network.lNetworkEvents & (FD_WRITE | FD_CONNECT)) {
                    descriptors[index].revents |= LYNXER_POLLOUT;
                }
                if (network.iErrorCode[FD_CLOSE_BIT] != 0) {
                    descriptors[index].revents |= LYNXER_POLLIN;
                }
            }
            ++ready;
        }
    } else if (signaled == WSA_WAIT_FAILED) {
        ready = -1;
    }

    for (WSAEVENT event : events) {
        if (event != WSA_INVALID_EVENT) {
            ::WSACloseEvent(event);
        }
    }
    return ready;
}

#endif // _WIN32
