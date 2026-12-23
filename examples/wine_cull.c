/* Glide2 backface-culling differential test.
 *
 * Draws a clockwise triangle on the left half and its counter-clockwise twin
 * on the right half under each GrCullMode_t value, then reads both centres
 * through grLfbReadRegion. Run beside a reference glide2x.dll and GlideVK's;
 * the reference defines which raw screen-space winding each mode culls.
 */
#include <windows.h>
#include <stdio.h>

typedef struct { float sow, tow, oow; } GrTmuVertex;
typedef struct {
    float x, y, z, r, g, b, ooz, a, oow;
    GrTmuVertex tmuvtx[2];
} GrVertex;

typedef void(__stdcall *v_fn)(void);
typedef int(__stdcall *query_fn)(void *);
typedef void(__stdcall *sel_fn)(int);
typedef int(__stdcall *winopen_fn)(size_t, unsigned int, int, int, int, int, int);
typedef void(__stdcall *winclose_fn)(void);
typedef void(__stdcall *clear_fn)(unsigned int, unsigned char, unsigned int);
typedef void(__stdcall *swap_fn)(int);
typedef void(__stdcall *combine_fn)(int, int, int, int, int);
typedef void(__stdcall *cull_fn)(int);
typedef void(__stdcall *tri_fn)(void *, void *, void *);
typedef int(__stdcall *readregion_fn)(unsigned int, unsigned int, unsigned int,
                                      unsigned int, unsigned int, unsigned int, void *);

#define GR_RES_640x480 7
#define GR_ORIGIN_UPPER_LEFT 0
#define GR_COLORFORMAT_ARGB 0
#define GR_CULL_DISABLE 0
#define GR_CULL_NEGATIVE 1
#define GR_CULL_POSITIVE 2
#define GR_COMBINE_FUNCTION_LOCAL 1
#define GR_COMBINE_FACTOR_NONE 0
#define GR_COMBINE_LOCAL_ITERATED 0
#define GR_COMBINE_OTHER_NONE 0
#define GR_BUFFER_FRONTBUFFER 0
#define W 640.0f
#define H 480.0f

static LRESULT CALLBACK wndproc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_DESTROY) { PostQuitMessage(0); return 0; }
    return DefWindowProcA(h, m, w, l);
}

static void vertex(GrVertex *v, float x, float y) {
    v->x = x; v->y = y;
    v->r = v->g = v->b = v->a = 255.0f;
    v->ooz = v->oow = v->tmuvtx[0].oow = v->tmuvtx[1].oow = 1.0f;
}

static const char *classify(unsigned short p) {
    int r = (p >> 11) & 31, g = (p >> 5) & 63, b = p & 31;
    if (r < 8 && g < 8 && b < 8) return "black";
    return "drawn";
}

int main(void) {
    HMODULE dll = LoadLibraryA("glide2x.dll");
    if (!dll) { fprintf(stderr, "FAIL: no glide2x.dll\n"); return 1; }
    v_fn grGlideInit = (v_fn)GetProcAddress(dll, "_grGlideInit@0");
    query_fn grSstQueryHardware = (query_fn)GetProcAddress(dll, "_grSstQueryHardware@4");
    sel_fn grSstSelect = (sel_fn)GetProcAddress(dll, "_grSstSelect@4");
    winopen_fn grSstWinOpen = (winopen_fn)GetProcAddress(dll, "_grSstWinOpen@28");
    winclose_fn grSstWinClose = (winclose_fn)GetProcAddress(dll, "_grSstWinClose@0");
    v_fn grGlideShutdown = (v_fn)GetProcAddress(dll, "_grGlideShutdown@0");
    clear_fn grBufferClear = (clear_fn)GetProcAddress(dll, "_grBufferClear@12");
    swap_fn grBufferSwap = (swap_fn)GetProcAddress(dll, "_grBufferSwap@4");
    combine_fn grColorCombine = (combine_fn)GetProcAddress(dll, "_grColorCombine@20");
    combine_fn grAlphaCombine = (combine_fn)GetProcAddress(dll, "_grAlphaCombine@20");
    cull_fn grCullMode = (cull_fn)GetProcAddress(dll, "_grCullMode@4");
    tri_fn grDrawTriangle = (tri_fn)GetProcAddress(dll, "_grDrawTriangle@12");
    readregion_fn grLfbReadRegion = (readregion_fn)GetProcAddress(dll, "_grLfbReadRegion@28");
    if (!grGlideInit || !grSstWinOpen || !grCullMode || !grDrawTriangle || !grLfbReadRegion) {
        fprintf(stderr, "FAIL: missing exports\n"); return 1;
    }

    WNDCLASSA wc = {0};
    wc.lpfnWndProc = wndproc; wc.hInstance = GetModuleHandleA(NULL); wc.lpszClassName = "GVKcull";
    RegisterClassA(&wc);
    HWND hwnd = CreateWindowExA(0, "GVKcull", "Glide cull diff", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                                CW_USEDEFAULT, CW_USEDEFAULT, 640, 480, NULL, NULL, wc.hInstance, NULL);
    grGlideInit();
    char hw[256] = {0}; grSstQueryHardware(hw); grSstSelect(0);
    if (!grSstWinOpen((size_t)hwnd, GR_RES_640x480, -1, GR_COLORFORMAT_ARGB,
                      GR_ORIGIN_UPPER_LEFT, 2, 1)) {
        fprintf(stderr, "FAIL: grSstWinOpen\n"); return 2;
    }
    grColorCombine(GR_COMBINE_FUNCTION_LOCAL, GR_COMBINE_FACTOR_NONE,
                   GR_COMBINE_LOCAL_ITERATED, GR_COMBINE_OTHER_NONE, 0);
    grAlphaCombine(GR_COMBINE_FUNCTION_LOCAL, GR_COMBINE_FACTOR_NONE,
                   GR_COMBINE_LOCAL_ITERATED, GR_COMBINE_OTHER_NONE, 0);

    /* In raw upper-left screen coordinates, top -> lower-right -> lower-left
     * has positive signed area; reversing B/C gives negative signed area. */
    GrVertex a[2], b[2], c[2];
    vertex(&a[0], 80, 120);  vertex(&a[1], 400, 120);
    vertex(&b[0], 280, 380); vertex(&b[1], 560, 380);
    vertex(&c[0], 40, 380);  vertex(&c[1], 240, 380);

    static const int modes[] = {GR_CULL_POSITIVE, GR_CULL_NEGATIVE, GR_CULL_DISABLE};
    static const char *names[] = {"positive", "negative", "disable"};
    for (int m = 0; m < 3; ++m) {
        grCullMode(modes[m]);
        for (int f = 0; f < 20; ++f) {
            MSG msg;
            while (PeekMessageA(&msg, NULL, 0, 0, PM_REMOVE)) { TranslateMessage(&msg); DispatchMessageA(&msg); }
            grBufferClear(0x00000000, 0xff, 0xffff);
            grDrawTriangle(&a[0], &b[0], &c[0]);
            grDrawTriangle(&a[1], &c[1], &b[1]);
            grBufferSwap(1);
            Sleep(8);
        }
        unsigned short left = 0xffff, right = 0xffff;
        grLfbReadRegion(GR_BUFFER_FRONTBUFFER, 120, 250, 1, 1, 2, &left);
        grLfbReadRegion(GR_BUFFER_FRONTBUFFER, 440, 250, 1, 1, 2, &right);
        printf("%s: cw/left=%s ccw/right=%s\n", names[m], classify(left), classify(right));
    }

    grSstWinClose();
    grGlideShutdown();
    DestroyWindow(hwnd);
    return 0;
}
