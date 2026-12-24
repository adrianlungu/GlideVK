// Checks crates/glide2x/src/metal_fatigue.rs against the game's own libraries.
// Plays silence through Miles while the main thread compares floats and calls
// Miles as the game does. Run it on an Apple silicon Mac, as MFatigue.exe
// beside copies of MSS32.DLL, _inmm.dll, the vorbis DLLs, GlideRendEng.dll and
// the glide2x.dll to test (the game's files are not in this repository):
//
//   i686-w64-mingw32-dlltool -d examples/mss32.def -l /tmp/libmss32.a
//   i686-w64-mingw32-gcc -O1 -o MFatigue.exe examples/wine_metal_fatigue.c /tmp/libmss32.a
//   wine MFatigue.exe [seconds]
//
// Exits 0 if no compare went wrong and the particle guard works.
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define AIL(type) __declspec(dllimport) type __stdcall
AIL(int) AIL_startup(void);
AIL(void) AIL_shutdown(void);
AIL(int) AIL_waveOutOpen(void **driver, void *unused, int device, void *format);
AIL(void) AIL_waveOutClose(void *driver);
AIL(void *) AIL_allocate_sample_handle(void *driver);
AIL(void) AIL_release_sample_handle(void *sample);
AIL(void) AIL_init_sample(void *sample);
AIL(int) AIL_set_sample_file(void *sample, const void *file, int block);
AIL(void) AIL_set_sample_volume(void *sample, int volume);
AIL(void) AIL_set_sample_pan(void *sample, int pan);
AIL(void) AIL_start_sample(void *sample);
AIL(void) AIL_end_sample(void *sample);
AIL(unsigned) AIL_sample_status(void *sample);
AIL(void) AIL_set_digital_master_volume(void *driver, int volume);

enum { SAMPLES = 8, DATA = 22050, COLOUR_READ = 0xfe3d };
static unsigned char wav[44 + DATA];
static volatile float age = 30.0f, lifetime = 29.0f;

static void put(int at, unsigned value, int size) { memcpy(wav + at, &value, size); }

static void make_silence(void) {
  memset(wav, 0x80, sizeof wav);  // 8-bit silence
  memcpy(wav, "RIFF", 4); put(4, 36 + DATA, 4); memcpy(wav + 8, "WAVEfmt ", 8);
  put(16, 16, 4); put(20, 1, 2); put(22, 1, 2); put(24, 22050, 4); put(28, 22050, 4);
  put(32, 1, 2); put(34, 8, 2); memcpy(wav + 36, "data", 4); put(40, DATA, 4);
}

static int compare_is_wrong(void) {
  unsigned short status;
  __asm__ volatile("flds %1\n\tfcomps %2\n\tfnstsw %0"
                   : "=a"(status) : "m"(age), "m"(lifetime));
  return (status & 0x100) != 0;
}

// Enter the renderer's particle loop at its colour read, with the registers and
// stack of the real crash and one particle in the system. The loop should end,
// return here, and leave the x87 stack empty.
static int guard_works(char *renderer) {
  static int system_of_one[8] = {1};
  static char *site;
  static unsigned short environment[14];
  static unsigned stack_error;
  site = renderer + COLOUR_READ;
  __asm__ volatile(
      "fninit\n\tfincstp\n\tfincstp\n\tfincstp\n\tfincstp\n\t"
      "pushal\n\tmovl %%esp, %%edi\n\tpushl %%edi\n\t"
      "call 1f\n\tjmp 2f\n"
      "1:\tsubl $0x5c, %%esp\n\tpushl %%ebx\n\tpushl %%ebp\n\tpushl %%esi\n\tpushl %%edi\n\t"
      "movl $0, 0x14(%%esp)\n\tmovl %2, 0x18(%%esp)\n\t"
      "movl $0x1e, %%eax\n\tmovl $4, %%ecx\n\tflds %3\n\tjmp *%4\n"
      "2:\tpopl %%edi\n\tsubl %%esp, %%edi\n\tmovl %%edi, %0\n\t"
      "fnstenv %1\n\tpopal\n\tfninit"
      : "=m"(stack_error), "=m"(environment)
      : "i"(system_of_one), "m"(age), "m"(site)
      : "memory", "cc");
  printf("guard: stack off by %u, x87 tags=%04x\n", stack_error, environment[4]);
  return stack_error == 0 && environment[4] == 0xffff;
}

int main(int argc, char **argv) {
  int seconds = argc > 1 ? atoi(argv[1]) : 15;
  WAVEFORMATEX format = {WAVE_FORMAT_PCM, 2, 22050, 88200, 4, 16, 0};
  void *driver = NULL, *samples[SAMPLES];
  unsigned long long compares = 0, wrong = 0, calls = 0;
  setvbuf(stdout, NULL, _IONBF, 0);
  // Unresolved: only the header and the code at COLOUR_READ are used.
  char *renderer = (char *)LoadLibraryExA("GlideRendEng.dll", NULL, DONT_RESOLVE_DLL_REFERENCES);
  HMODULE glide = LoadLibraryA("glide2x.dll");
  int(__stdcall *open)(unsigned, unsigned, int, int, int, int, int) =
      glide ? (void *)GetProcAddress(glide, "_grSstWinOpen@28") : NULL;
  if (!renderer || !open) { printf("cannot load the libraries (%lu)\n", GetLastError()); return 2; }
  make_silence();
  AIL_startup();
  if (AIL_waveOutOpen(&driver, NULL, -1, &format)) { printf("Miles has no sound device\n"); return 2; }
  AIL_set_digital_master_volume(driver, 0);
  for (int i = 0; i < SAMPLES; i++) samples[i] = AIL_allocate_sample_handle(driver);
  open(0, 7, 0, 0, 0, 2, 1);  // installs the fixes; needs no display to do so

  DWORD end = GetTickCount() + seconds * 1000, longest = 0;
  while ((LONG)(end - GetTickCount()) > 0) {
    for (int i = 0; i < 20000; i++, compares++) wrong += compare_is_wrong();
    DWORD start = GetTickCount();
    for (int i = 0; i < SAMPLES; i++, calls += 6) {
      if (!samples[i]) continue;
      if (AIL_sample_status(samples[i]) != 4 || rand() % 50 == 0) {  // 4: playing
        AIL_end_sample(samples[i]);
        AIL_init_sample(samples[i]);
        AIL_set_sample_file(samples[i], wav, -1);
        AIL_start_sample(samples[i]);
      }
      AIL_set_sample_volume(samples[i], rand() % 128);
      AIL_set_sample_pan(samples[i], rand() % 128);
    }
    if (GetTickCount() - start > longest) longest = GetTickCount() - start;
  }
  printf("compares=%llu wrong=%llu Miles calls=%llu longest batch=%lums\n",
         compares, wrong, calls, longest);
  for (int i = 0; i < SAMPLES; i++) if (samples[i]) AIL_release_sample_handle(samples[i]);
  AIL_waveOutClose(driver);
  AIL_shutdown();
  printf("Miles closed\n");
  // Last: without the fix this is the game's crash.
  return !(guard_works(renderer) && wrong == 0);
}
