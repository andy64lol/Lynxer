#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

extern "C" int lynxer_cpp_run_tool(const char* exe, char* const* argv) {
    if (exe == nullptr || argv == nullptr) return -1;
    pid_t pid = fork();
    if (pid < 0) return -1;
    if (pid == 0) {
        execv(exe, argv);
        _exit(127);
    }
    int status = 0;
    if (waitpid(pid, &status, 0) < 0) return -1;
    if (WIFEXITED(status)) return WEXITSTATUS(status);
    return -1;
}
