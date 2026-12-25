// Times a frame of 3,600 small textured triangles, and prints a checksum of the
// image so that two builds of glide2x.dll can be compared. Run it beside each,
// with GLIDEVK_FPS=0 and without GLIDEVK_LOG, which costs more than drawing:
//
//   i686-w64-mingw32-gcc -O2 -o wine_draws.exe examples/wine_draws.c
//   wine wine_draws.exe <triangles per texture> <ms of game work per frame> [frames]
//   wine wine_draws.exe check [seed]
//
// "check" draws random frames that also change the clip window, clear, replace
// textures and switch blending between draws, and prints a checksum for each.
#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
typedef struct {
  float sow, tow, oow;
} Tmu;
typedef struct {
  float x, y, z, r, g, b, ooz, a, oow;
  Tmu t[2];
} V;
typedef struct {
  unsigned small, large, aspect, format;
  const void* data;
} Info;
#define F(ret, name, ...)                        \
  typedef ret(__stdcall* name##_t)(__VA_ARGS__); \
  static name##_t name
F(int, grSstWinOpen, HWND, unsigned, int, int, int, int, int);
F(void, grBufferClear, unsigned, int, unsigned);
F(void, grBufferSwap, int);
F(void, grColorCombine, int, int, int, int, int);
F(void, grTexDownloadMipMap, int, unsigned, int, Info*);
F(void, grTexSource, int, unsigned, int, Info*);
F(void, grDrawTriangle, V*, V*, V*);
F(void, grTexDownloadTable, int, int, void*);
F(void, grAlphaBlendFunction, int, int, int, int);
F(void, grClipWindow, unsigned, unsigned, unsigned, unsigned);
F(void, grDepthBufferMode, int);
F(void, grDepthMask, int);
F(void, grDepthBufferFunction, int);
F(void, grColorMask, int, int);
F(void, grTexClampMode, int, int, int);
F(void, grConstantColorValue, unsigned);
F(int, grLfbReadRegion, int, unsigned, unsigned, unsigned, unsigned, unsigned, void*);
enum { TRIS = 3600, TEX = 96 };

static double now(void) {
  LARGE_INTEGER c, f;
  QueryPerformanceCounter(&c);
  QueryPerformanceFrequency(&f);
  return c.QuadPart * 1000.0 / f.QuadPart;
}
static int cmp(const void* a, const void* b) {
  double d = *(double*)a - *(double*)b;
  return d < 0 ? -1 : d > 0;
}
static double med(double* v, int n) {
  qsort(v, n, sizeof *v, cmp);
  return v[n / 2];
}
static unsigned short img[1600 * 1200];
static unsigned long long checksum(int* lit) {
  unsigned long long sum = 1469598103934665603ull;
  grLfbReadRegion(0, 0, 0, 1600, 1200, 3200, img);
  *lit = 0;
  for (int i = 0; i < 1600 * 1200; i++) {
    sum = (sum ^ img[i]) * 1099511628211ull;
    *lit += img[i] != img[0];
  }
  return sum;
}
static int check(V (*v)[3], Info* inf) {
  static unsigned short other[64 * 64];
  for (int round = 0; round < 40; round++) {
    int frames = 1 + rand() % 4;  // unread frames overlap
    for (int f = 0; f < frames; f++) {
      grClipWindow(0, 0, 1600, 1200);
      grColorMask(1, 0);
      grDepthMask(1);
      grBufferClear(rand() & 0xffffff, 0, 65535);
      for (int i = 0; i < 600; i++) {
        int k = rand() % TRIS, x = rand() % TEX;
        switch (rand() % 24) {
          case 0: {
            int l = rand() % 800, t = rand() % 600;
            grClipWindow(l, t, l + 200 + rand() % 600, t + 200 + rand() % 400);
            break;
          }
          case 1:
            grClipWindow(0, 0, 1600, 1200);
            break;
          case 2:
            grBufferClear(rand() & 0xffffff, 0, rand() % 65536);
            break;
          case 3: {
            for (int j = 0; j < 64 * 64; j++) other[j] = j * (round + 7) + i;
            Info n = inf[x];
            n.data = other;
            grTexDownloadMipMap(0, x * 0x4000, 3, &n);
            break;
          }
          case 4:
            grAlphaBlendFunction(1, 5, 4, 0);
            break;
          case 5:
            grAlphaBlendFunction(4, 0, 4, 0);
            break;
          case 6:
            grDepthBufferMode(rand() % 2);
            grDepthBufferFunction(rand() % 2 ? 3 : 7);
            grDepthMask(rand() % 2);
            break;
          case 7:
            grColorMask(rand() % 4 > 0, 0);
            break;
          case 8:
            grTexClampMode(0, rand() % 2, rand() % 2);
            break;
          case 9:
            grConstantColorValue(rand());
            grColorCombine(rand() % 2 ? 3 : 1, 1, rand() % 2, 1, 0);
            break;
          case 10:
          case 11:
          case 12:
          case 13:
            grTexSource(0, x * 0x4000, 3, &inf[x]);
            break;
        }
        grDrawTriangle(&v[k][0], &v[k][1], &v[k][2]);
      }
      grBufferSwap(1);
    }
    int lit;
    unsigned long long sum = checksum(&lit);
    printf("%2d %016llx lit=%d%%\n", round, sum, lit / 19200);
  }
  return 0;
}
int main(int c, char** a) {
  int run = c > 1 ? atoi(a[1]) : 8;
  double game = c > 2 ? atof(a[2]) : 0;
  int frames = c > 3 ? atoi(a[3]) : 300;
  setvbuf(stdout, 0, _IONBF, 0);
  HMODULE d = LoadLibraryA("glide2x.dll");
#define G(n)                                 \
  if (!(n = (void*)GetProcAddress(d, #n))) { \
    printf("no %s\n", #n);                   \
    return 2;                                \
  }
  G(grSstWinOpen)
  G(grBufferClear)
  G(grBufferSwap)
  G(grColorCombine) G(grTexDownloadMipMap) G(grTexSource) G(grDrawTriangle) G(grTexDownloadTable)
      G(grAlphaBlendFunction) G(grLfbReadRegion) G(grClipWindow) G(grDepthBufferMode) G(grDepthMask)
          G(grDepthBufferFunction) G(grColorMask) G(grTexClampMode) G(grConstantColorValue)
              WNDCLASSA wc = {.lpfnWndProc = DefWindowProcA, .lpszClassName = "b"};
  RegisterClassA(&wc);
  HWND h = CreateWindowExA(0, "b", "b", WS_POPUP | WS_VISIBLE, 0, 0, 1600, 1200, 0, 0, 0, 0);
  if (!grSstWinOpen(h, 14, 0, 0, 0, 2, 1)) {
    printf("open failed\n");
    return 2;
  }
  static unsigned short px[64 * 64];
  static unsigned pal[256];
  static Info inf[TEX];
  for (int i = 0; i < 256; i++) pal[i] = i * 0x010203;
  grTexDownloadTable(0, 2, pal);
  for (int t = 0; t < TEX; t++) {
    for (int i = 0; i < 64 * 64; i++) px[i] = (i * 31 + t * 977) ^ (i >> 3);
    inf[t] = (Info){2, 2, 3, t % 3 ? 0xa : 0x5, px};
    grTexDownloadMipMap(0, t * 0x4000, 3, &inf[t]);
  }
  static V v[TRIS][3];
  srand(1);
  for (int i = 0; i < TRIS; i++) {
    float x = rand() % 1540, y = rand() % 1140;
    for (int k = 0; k < 3; k++)
      v[i][k] = (V){x + (k == 1) * 50 + rand() % 8,
                    y + (k == 2) * 50 + rand() % 8,
                    0,
                    rand() % 256,
                    rand() % 256,
                    rand() % 256,
                    1000 + rand() % 60000,
                    200,
                    1,
                    {{(k == 1) * 256, (k == 2) * 256, 1}}};
  }
  if (c > 1 && !strcmp(a[1], "check")) {
    srand(c > 2 ? atoi(a[2]) : 1);
    return check(v, inf);
  }
  double *S = malloc(8 * frames), *P = malloc(8 * frames), *T = malloc(8 * frames);
  double prev = now();
  for (int f = 0; f < frames; f++) {
    MSG m;
    while (PeekMessageA(&m, 0, 0, 0, PM_REMOVE)) DispatchMessageA(&m);
    double t = now();
    while (now() - t < game);
    t = now();
    grBufferClear(0x00203040, 0, 65535);
    for (int i = 0; i < TRIS; i++) {
      if (i % run == 0) {
        int x = (i / run * 7) % TEX;
        grTexSource(0, x * 0x4000, 3, &inf[x]);
        grColorCombine(3, 1, 0, 1, 0);
        if ((i / run) % 10 == 9)
          grAlphaBlendFunction(1, 5, 4, 0);
        else
          grAlphaBlendFunction(4, 0, 4, 0);
      }
      grDrawTriangle(&v[i][0], &v[i][1], &v[i][2]);
    }
    double u = now();
    grBufferSwap(1);
    double w = now();
    S[f] = u - t;
    P[f] = w - u;
    T[f] = w - prev;
    prev = w;
  }
  int lit;
  unsigned long long sum = checksum(&lit);
  int k = frames / 5;
  printf("run=%-3d game=%.1f  draw=%.2f  swap=%.2f  frame=%.2f ms  image=%016llx lit=%d%%\n", run,
         game, med(S + k, frames - k), med(P + k, frames - k), med(T + k, frames - k), sum,
         lit / 19200);
  return 0;
}
