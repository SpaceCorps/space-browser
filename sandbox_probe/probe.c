/* Fixed engine-free Linux capability probe. Not the browser renderer. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

#if !defined(__linux__) || !defined(__x86_64__) || defined(__ILP32__)
#error "Only Linux x86_64 LP64 has an audited syscall ABI for this probe"
#endif
extern char **environ;
#define DENIED (SECCOMP_RET_ERRNO | (uint32_t)EACCES)
#define RET(v) BPF_STMT(BPF_RET | BPF_K, (v))
#define LD_NR BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr))
#define LD_FD BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, args[0]))
#define JEQ(v,t,f) BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, (v), (t), (f))

static int restrict_process(void) {
    /* Allow exactly read(stdin), write(stdout), exit and exit_group. No
       filesystem, sockets, process creation, privilege or credential syscalls.
       The process is already exec'd and dynamic libraries loaded. */
    struct sock_filter filter[] = {
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, arch)),
        JEQ(AUDIT_ARCH_X86_64, 1, 0), RET(SECCOMP_RET_KILL_PROCESS),
        LD_NR,
        JEQ(SYS_read, 0, 4), LD_FD, JEQ(STDIN_FILENO, 0, 1), RET(SECCOMP_RET_ALLOW), RET(DENIED),
        JEQ(SYS_write, 0, 4), LD_FD, JEQ(STDOUT_FILENO, 0, 1), RET(SECCOMP_RET_ALLOW), RET(DENIED),
        JEQ(SYS_exit, 0, 1), RET(SECCOMP_RET_ALLOW),
        JEQ(SYS_exit_group, 0, 1), RET(SECCOMP_RET_ALLOW),
        RET(DENIED),
    };
    struct sock_fprog program = { .len = (unsigned short)(sizeof(filter)/sizeof(filter[0])), .filter = filter };
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0) return 0;
    if (prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1) return 0;
    return prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &program) == 0;
}
static void finish(int code) { syscall(SYS_exit_group, code); __builtin_unreachable(); }
static int emit(const char *msg, size_t n) {
    return syscall(SYS_write, STDOUT_FILENO, msg, n) == (long)n;
}
#define SAY(s) emit((s), sizeof(s)-1)
/* Check a policy-specific denial without ever reading synthetic file contents.
   No successful probe path is considered safe; exit immediately on unexpected
   success. The only possible process created on a failed policy is a child
   which immediately exits without performing any external action. */
#define EXPECT_DENIED(call) do { errno = 0; if ((call) != -1 || errno != EACCES) finish(3); } while (0)

int main(int argc, char **argv) {
    if (argc != 2 || strcmp(argv[1], "--fixed-synthetic-worker") != 0) return 2;
    if (environ == NULL || environ[0] != NULL) return 2;
    uid_t own_uid = getuid();
    if (own_uid == 0) return 2; /* This is not a privileged host setup. */
    if (!restrict_process()) return 4; /* No fallback to an unrestricted probe. */
    if (!SAY("READY\n")) finish(5);
    char ack = 0;
    if (syscall(SYS_read, STDIN_FILENO, &ack, 1) != 1 || ack != 'P') finish(6);
    EXPECT_DENIED(syscall(SYS_openat, AT_FDCWD, "probe-canary.txt", O_RDONLY|O_CLOEXEC, 0));
    /* No truncate/create flags: even if unexpectedly allowed, do not modify the canary. */
    EXPECT_DENIED(syscall(SYS_openat, AT_FDCWD, "probe-canary.txt", O_WRONLY|O_CLOEXEC, 0));
    EXPECT_DENIED(syscall(SYS_socket, AF_INET, SOCK_STREAM|SOCK_CLOEXEC, 0));
    EXPECT_DENIED(syscall(SYS_socket, AF_UNIX, SOCK_STREAM|SOCK_CLOEXEC, 0));
    /* Socket creation only: no connect, bind, external endpoint or packet. */
    errno = 0;
    long child = syscall(SYS_fork);
    if (child == 0) finish(7);
    if (child != -1 || errno != EACCES) finish(3);
    /* Harmless same-UID operation even if the policy were malformed. */
    EXPECT_DENIED(syscall(SYS_setuid, own_uid));
    EXPECT_DENIED(syscall(SYS_getuid));
    /* No inherited credential lookup or real credential data: empty env was
       independently required before the filter; even an ID syscall is denied. */
    EXPECT_DENIED(syscall(SYS_write, STDERR_FILENO, "", 0));
    if (!SAY("DENIED file-read file-write inet-socket unix-socket fork same-uid getuid stderr\n")) finish(5);
    finish(0);
}
