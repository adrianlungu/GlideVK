// Shows the Rosetta 2 fault that crates/glide2x/src/metal_fatigue.rs works
// around: a signal that lands inside an x87 compare can flip its result, even
// when the handler does nothing. No Wine involved. On an Apple silicon Mac:
//
//   clang -arch x86_64 -O1 -o /tmp/x87_signal examples/x87_signal.c && /tmp/x87_signal
//
// Exits 1 if any `30 < 29` came out true.
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <time.h>

static volatile float age = 30.0f, lifetime = 29.0f;
static volatile int stop;
static pthread_t main_thread;

static void on_signal(int signal) { (void)signal; }

static void *interrupt(void *unused) {
  while (!stop) {
    pthread_kill(main_thread, SIGUSR1);
    for (volatile int i = 0; i < 2000; i++) {}
  }
  return unused;
}

static unsigned long long wrong_compares(int seconds, unsigned long long *total) {
  unsigned long long wrong = 0;
  time_t end = time(NULL) + seconds;
  *total = 0;
  while (time(NULL) < end)
    for (int i = 0; i < 20000; i++, ++*total) {
      unsigned short status;
      __asm__ volatile("flds %1\n\tfcomps %2\n\tfnstsw %0"
                       : "=a"(status) : "m"(age), "m"(lifetime));
      wrong += (status & 0x100) != 0;  // C0: less than, or unordered
    }
  return wrong;
}

int main(void) {
  unsigned long long total, wrong;
  pthread_t thread;
  main_thread = pthread_self();
  signal(SIGUSR1, on_signal);
  wrong = wrong_compares(3, &total);
  printf("no signals:   %llu of %llu wrong\n", wrong, total);
  pthread_create(&thread, NULL, interrupt, NULL);
  wrong = wrong_compares(5, &total);
  stop = 1;
  pthread_join(thread, NULL);
  printf("with signals: %llu of %llu wrong\n", wrong, total);
  return wrong != 0;
}
