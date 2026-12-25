/* measure: run a command and report the resource use of that process alone
 * (excluding children such as git): wall time, user+sys CPU, peak RSS.
 * Uses PTRACE_O_TRACEEXIT to sample /proc/<pid>/{stat,status} right before exit.
 * usage: measure <label> cmd args...      output: one TSV line on fd 3 if open, else stderr */
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <signal.h>
#include <time.h>
#include <sys/ptrace.h>
#include <sys/wait.h>

static double now(void) { struct timespec ts; clock_gettime(CLOCK_MONOTONIC, &ts); return ts.tv_sec + ts.tv_nsec / 1e9; }

int main(int argc, char **argv)
{
	if (argc < 3) { fprintf(stderr, "usage: measure label cmd...\n"); return 2; }
	double t0 = now();
	pid_t pid = fork();
	if (pid == 0) { raise(SIGSTOP); execvp(argv[2], argv + 2); perror("exec"); _exit(127); }
	int status; long hz = sysconf(_SC_CLK_TCK);
	waitpid(pid, &status, WUNTRACED);
	if (ptrace(PTRACE_SEIZE, pid, 0, PTRACE_O_TRACEEXIT) < 0) { perror("ptrace"); return 2; }
	kill(pid, SIGCONT);
	unsigned long ut = 0, st = 0; unsigned long long runns = 0; long hwm = 0; int code = 0;
	for (;;) {
		if (waitpid(pid, &status, 0) < 0) break;
		if (WIFEXITED(status)) { code = WEXITSTATUS(status); break; }
		if (WIFSIGNALED(status)) { code = 128 + WTERMSIG(status); break; }
		if (WIFSTOPPED(status)) {
			int sig = WSTOPSIG(status);
			if ((status >> 8) == (SIGTRAP | (PTRACE_EVENT_EXIT << 8))) {
				char path[64], buf[4096]; FILE *f;
				snprintf(path, sizeof path, "/proc/%d/stat", pid);
				if ((f = fopen(path, "r"))) { if (fgets(buf, sizeof buf, f)) { char *p = strrchr(buf, ')'); if (p) sscanf(p + 2, "%*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %lu %lu", &ut, &st); } fclose(f); }
				snprintf(path, sizeof path, "/proc/%d/schedstat", pid);
				if ((f = fopen(path, "r"))) { if (fscanf(f, "%llu", &runns) != 1) runns = 0; fclose(f); }
				snprintf(path, sizeof path, "/proc/%d/status", pid);
				if ((f = fopen(path, "r"))) { while (fgets(buf, sizeof buf, f)) if (!strncmp(buf, "VmHWM:", 6)) hwm = atol(buf + 6); fclose(f); }
				ptrace(PTRACE_CONT, pid, 0, 0);
			} else if ((status >> 16) != 0) {
				ptrace(PTRACE_CONT, pid, 0, 0);          /* other ptrace event / group-stop */
			} else {
				ptrace(PTRACE_CONT, pid, 0, sig == SIGSTOP || sig == SIGTRAP ? 0 : sig);
			}
		}
	}
	double wall = now() - t0;
	FILE *out = fdopen(3, "w"); if (!out) out = stderr;
	fprintf(out, "%s\twall=%.4f\tcpu=%.4f\tuser=%.2f\tsys=%.2f\trss_kb=%ld\texit=%d\n", argv[1], wall, runns ? runns / 1e9 : (double)(ut + st) / hz, (double)ut / hz, (double)st / hz, hwm, code);
	return code;
}
