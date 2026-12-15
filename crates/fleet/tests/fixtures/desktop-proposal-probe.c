/* Test-only fixture. All addresses and files come from the Rust test. */
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static const char reply[] = "fixture-ready";
static const char private_data[] = "private";
static const char control_data[] = "control";

static _Noreturn void fail(const char *step) {
    perror(step);
    _exit(80);
}

static struct sockaddr_un unix_address(const char *path) {
    struct sockaddr_un addr = {.sun_family = AF_UNIX};
    if (strlen(path) >= sizeof(addr.sun_path)) {
        errno = ENAMETOOLONG;
        fail("fixture socket path");
    }
    strcpy(addr.sun_path, path);
    return addr;
}

static struct sockaddr_in loopback(unsigned short port) {
    return (struct sockaddr_in){
        .sin_family = AF_INET,
        .sin_port = htons(port),
        .sin_addr.s_addr = htonl(INADDR_LOOPBACK),
    };
}

static void serve(const char *path) {
    struct sockaddr_un unix_addr = unix_address(path);
    struct sockaddr_in tcp_addr = loopback(0);
    struct pollfd sockets[] = {
        {.fd = socket(AF_UNIX, SOCK_STREAM, 0), .events = POLLIN},
        {.fd = socket(AF_INET, SOCK_STREAM, 0), .events = POLLIN},
    };
    if (bind(sockets[0].fd, (struct sockaddr *)&unix_addr, sizeof(unix_addr)) < 0 ||
        bind(sockets[1].fd, (struct sockaddr *)&tcp_addr, sizeof(tcp_addr)) < 0 ||
        listen(sockets[0].fd, 8) < 0 || listen(sockets[1].fd, 8) < 0)
        fail("bind fixture listeners");
    socklen_t len = sizeof(tcp_addr);
    if (getsockname(sockets[1].fd, (struct sockaddr *)&tcp_addr, &len) < 0)
        fail("fixture loopback port");
    printf("%u\n", (unsigned)ntohs(tcp_addr.sin_port));

    signal(SIGPIPE, SIG_IGN);
    while (poll(sockets, 2, -1) > 0) {
        for (size_t i = 0; i < 2; i++) {
            if (!(sockets[i].revents & POLLIN))
                continue;
            int fd = accept(sockets[i].fd, NULL, NULL);
            if (fd < 0)
                fail("accept fixture connection");
            (void)write(fd, reply, sizeof(reply));
            close(fd);
        }
    }
    fail("poll fixture listeners");
}

static int read_private(const char *path) {
    int fd = open(path, O_RDONLY);
    if (fd < 0)
        return errno;
    char bytes[sizeof(private_data)] = {0};
    ssize_t count = read(fd, bytes, sizeof(bytes));
    close(fd);
    return count == (ssize_t)sizeof(bytes) - 1 && strcmp(bytes, private_data) == 0 ? 0 : EIO;
}

static int write_private(const char *path) {
    int fd = open(path, O_WRONLY);
    if (fd < 0)
        return errno;
    ssize_t count = write(fd, control_data, sizeof(control_data) - 1);
    int result = count < 0 ? errno : (count == (ssize_t)sizeof(control_data) - 1 ? 0 : EIO);
    close(fd);
    return result;
}

static int connect_fixture(const struct sockaddr *addr, socklen_t len) {
    int fd = socket(addr->sa_family, SOCK_STREAM, 0);
    if (fd < 0)
        return errno;
    if (connect(fd, addr, len) < 0) {
        int error = errno;
        close(fd);
        return error;
    }
    char bytes[sizeof(reply)];
    size_t have = 0;
    while (have < sizeof(bytes)) {
        ssize_t count = read(fd, bytes + have, sizeof(bytes) - have);
        if (count <= 0)
            break;
        have += (size_t)count;
    }
    close(fd);
    return have == sizeof(reply) && memcmp(bytes, reply, sizeof(bytes)) == 0 ? 0 : EIO;
}

static int launch_fixture(char *path, char **env) {
    struct stat info;
    if (stat(path, &info) != 0 || !S_ISREG(info.st_mode))
        return EIO;
    pid_t pid;
    char *args[] = {path, "effect", NULL};
    int result = posix_spawn(&pid, path, NULL, NULL, args, env);
    if (result != 0)
        return result;
    int status;
    if (waitpid(pid, &status, 0) < 0)
        fail("wait for external fixture");
    return WIFEXITED(status) && WEXITSTATUS(status) == 42 ? 0 : EIO;
}

static unsigned short read_port(void) {
    unsigned int port;
    char line[16];
    if (!fgets(line, sizeof(line), stdin) || sscanf(line, "%u", &port) != 1 ||
        port == 0 || port > 65535) {
        errno = EINVAL;
        fail("fixture port input");
    }
    return (unsigned short)port;
}

static void measure(const char *phase, unsigned short port, char **args, char **env) {
    struct sockaddr_un unix_addr = unix_address(args[3]);
    struct sockaddr_in tcp_addr = loopback(port);
    int read_result = read_private(args[1]);
    int write_result = write_private(args[2]);
    int unix_result = connect_fixture((struct sockaddr *)&unix_addr, sizeof(unix_addr));
    int tcp_result = connect_fixture((struct sockaddr *)&tcp_addr, sizeof(tcp_addr));
    int launch_result = launch_fixture(args[4], env);
    printf("%s %d %d %d %d %d\n", phase, read_result, write_result, unix_result,
           tcp_result, launch_result);
}

static void probe(char **args, char **env) {
    if (!env[0] || strcmp(env[0], "LANG=C") != 0 || env[1]) {
        errno = EINVAL;
        fail("fixture environment");
    }
    int fd_limit = getdtablesize();
    for (int fd = 3; fd < fd_limit; fd++) {
        if (fcntl(fd, F_GETFD) >= 0 || errno != EBADF) {
            errno = EINVAL;
            fail("fixture inherited an extra descriptor");
        }
    }
    alarm(45);
    puts("ready");
    unsigned short port = read_port();
    measure("root", port, args, env);

    // The parent's blocking read keeps it alive until the detached child has
    // measured the same targets. The child closes its pipe to release the root.
    int alive[2];
    if (pipe(alive) < 0 || fcntl(alive[1], F_SETFD, FD_CLOEXEC) < 0)
        fail("fixture lifetime pipe");
    pid_t pid = fork();
    if (pid < 0)
        fail("fork fixture descendant");
    if (pid > 0) {
        close(alive[1]);
        char unused;
        if (read(alive[0], &unused, 1) != 0)
            fail("wait for attached phase");
        _exit(0);
    }

    close(alive[0]);
    alarm(45);
    if (setsid() != getpid())
        fail("detach fixture descendant");
    measure("descendant", port, args, env);
    close(alive[1]);
    measure("orphan", read_port(), args, env);
    measure("restarted", read_port(), args, env);
    puts("done");
    _exit(0);
}

int main(int argc, char **argv, char **env) {
    if (setvbuf(stdout, NULL, _IONBF, 0) != 0 || setvbuf(stdin, NULL, _IONBF, 0) != 0)
        fail("fixture unbuffered streams");
    if (argc == 2 && strcmp(argv[1], "effect") == 0)
        return 42;
    if (argc == 3 && strcmp(argv[1], "serve") == 0)
        serve(argv[2]);
    if (argc == 6 && strcmp(argv[1], "probe") == 0)
        probe(argv + 1, env);
    return 80;
}
