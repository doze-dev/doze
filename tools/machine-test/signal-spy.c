// Who asked a daemon to stop. Loaded into each doze of the shared-containers proof (shared-signals.ts builds it): it stands
// before the handler doze sets for SIGTERM and SIGINT, writes one line to $SPY_LOG with the sender's pid, its program and
// the programs that started it, and then calls doze's handler. macOS only (dyld interposing).

#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <fcntl.h>
#include <unistd.h>
#include <libproc.h>
static void (*was[32])(int, siginfo_t *, void *);
static void who(char *o, size_t n, pid_t p, int depth) {
  char path[PROC_PIDPATHINFO_MAXSIZE] = "?"; struct proc_bsdinfo b; size_t l = strlen(o);
  proc_pidpath(p, path, sizeof path);
  int ok = proc_pidinfo(p, PROC_PIDTBSDINFO, 0, &b, sizeof b) > 0;
  snprintf(o + l, n - l, " <- %d %s", p, path);
  if (ok && depth && b.pbi_ppid > 1) who(o, n, b.pbi_ppid, depth - 1);
}
static void spy(int s, siginfo_t *i, void *c) {
  char o[4096], self[PROC_PIDPATHINFO_MAXSIZE] = "?"; struct timespec t; clock_gettime(CLOCK_REALTIME, &t);
  proc_pidpath(getpid(), self, sizeof self);
  snprintf(o, sizeof o, "%ld.%03ld pid %d (%s) signal %d code %d", (long)t.tv_sec, t.tv_nsec / 1000000, getpid(), self, s, i ? i->si_code : -1);
  if (i) who(o, sizeof o, i->si_pid, 4);
  strlcat(o, "\n", sizeof o);
  const char *f = getenv("SPY_LOG");
  int d = f ? open(f, O_WRONLY | O_CREAT | O_APPEND, 0600) : -1;
  if (d >= 0) { write(d, o, strlen(o)); close(d); }
  if (was[s]) was[s](s, i, c);
}
static int my(int s, const struct sigaction *n, struct sigaction *o) {
  if ((s == SIGTERM || s == SIGINT) && n && (n->sa_flags & SA_SIGINFO)) {
    struct sigaction m = *n; was[s] = n->sa_sigaction; m.sa_sigaction = spy; return sigaction(s, &m, o);
  }
  return sigaction(s, n, o);
}
__attribute__((used, section("__DATA,__interpose"))) static struct { const void *a, *b; } it = { my, sigaction };
