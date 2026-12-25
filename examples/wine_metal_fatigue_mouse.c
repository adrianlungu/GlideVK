// Checks that a windowed Metal Fatigue leaves the mouse to the player while the
// pointer is off its picture (crates/glide2x/src/metal_fatigue.rs). Poses as
// the game: its build stamp, and its input object at the game's address, with
// an exclusive DirectInput mouse. Needs no display and none of the game's files.
// Run it on macOS beside the glide2x.dll to test:
//
//   i686-w64-mingw32-gcc -O1 -Wl,--image-base,0x400000,--disable-dynamicbase
//     -o mouse.exe examples/wine_metal_fatigue_mouse.c -ldinput -ldxguid
//   GLIDEVK_WINDOWED=1 wine mouse.exe
//
// Exits 0 if every step passed. Without GLIDEVK_WINDOWED it must fail.
#define DIRECTINPUT_VERSION 0x0500
#include <windows.h>
#include <dinput.h>
#include <stdio.h>

enum { INPUT_RVA = 0x120b24, TIMESTAMP = 0x38f253ba, IMAGE_SIZE = 0x17c000 };
static char room[0x200000];  // covers INPUT_RVA
static struct { void *result; void *input; IDirectInputDeviceA *mouse; } object;
static HWND game;
static int failures;

static void check(const char *what, int ok) {
  printf("%s  %s\n", ok ? "ok  " : "FAIL", what);
  failures += !ok;
}

static void pump(void) {
  MSG msg;
  while (PeekMessageA(&msg, 0, 0, 0, PM_REMOVE)) DispatchMessageA(&msg);
}

// The game's frame: read the mouse, and acquire it if that fails.
static int has_mouse_after(int ms) {
  DWORD end = GetTickCount() + ms;
  DIMOUSESTATE state;
  HRESULT hr;
  do {
    pump();
    hr = object.mouse->lpVtbl->GetDeviceState(object.mouse, sizeof state, &state);
    if (hr) object.mouse->lpVtbl->Acquire(object.mouse);
    Sleep(10);
  } while ((LONG)(end - GetTickCount()) > 0);
  return hr == DI_OK;
}

// Wine's Mac driver locks windows exactly while the pointer is confined.
static int confined(void) {
  RECT clip;
  GetClipCursor(&clip);
  return clip.right - clip.left < GetSystemMetrics(SM_CXVIRTUALSCREEN) - 2;
}

static void point_at(int x, int y) {
  POINT at = {x, y};
  ClientToScreen(game, &at);
  SetCursorPos(at.x, at.y);
}

int main(void) {
  setvbuf(stdout, NULL, _IONBF, 0);
  char *base = (char *)GetModuleHandleA(NULL);
  IMAGE_NT_HEADERS *nt = (void *)(base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
  DWORD old;
  if (base + INPUT_RVA < room || base + INPUT_RVA >= room + sizeof room) return 2;
  VirtualProtect(nt, sizeof *nt, PAGE_READWRITE, &old);
  nt->FileHeader.TimeDateStamp = TIMESTAMP;
  nt->OptionalHeader.SizeOfImage = IMAGE_SIZE;

  WNDCLASSA class = {.lpfnWndProc = DefWindowProcA, .hInstance = (HINSTANCE)base, .lpszClassName = "game"};
  RegisterClassA(&class);
  game = CreateWindowExA(0, "game", "game", WS_POPUP | WS_VISIBLE, 0, 0, 640, 480, 0, 0, class.hInstance, 0);
  HWND other = CreateWindowExA(0, "game", "other", WS_POPUP | WS_VISIBLE, 0, 0, 50, 50, 0, 0, class.hInstance, 0);
  SetForegroundWindow(game);
  pump();

  IDirectInputA *input;
  if (DirectInputCreateA(class.hInstance, DIRECTINPUT_VERSION, &input, NULL)
      || input->lpVtbl->CreateDevice(input, &GUID_SysMouse, &object.mouse, NULL)) return 2;
  object.mouse->lpVtbl->SetDataFormat(object.mouse, &c_dfDIMouse);
  object.mouse->lpVtbl->SetCooperativeLevel(object.mouse, game, DISCL_EXCLUSIVE | DISCL_FOREGROUND);
  *(void **)(base + INPUT_RVA) = &object;

  HMODULE glide = LoadLibraryA("glide2x.dll");
  int(__stdcall *open)(HWND, unsigned, int, int, int, int, int) =
      glide ? (void *)GetProcAddress(glide, "_grSstWinOpen@28") : NULL;
  if (!open) { printf("cannot load glide2x.dll (%lu)\n", GetLastError()); return 2; }
  open(game, 7, 0, 0, 0, 2, 1);  // 640x480; may fail without a display

  SetWindowPos(game, 0, 100, 100, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
  SetForegroundWindow(game);
  point_at(300, -10);
  check("pointer on the title bar: the game has no mouse", !has_mouse_after(400));
  check("  and the window is not locked", !confined());
  point_at(300, 200);
  check("pointer just moved onto the picture: not yet", !has_mouse_after(50));
  check("pointer rests on the picture: the game has the mouse", has_mouse_after(400));
  check("  and the pointer is confined to it", confined());
  SetForegroundWindow(other);
  pump();
  check("another window has the focus: the pointer is free", !confined());
  point_at(300, -10);
  SetForegroundWindow(game);
  check("title bar clicked: the game has no mouse", !has_mouse_after(400));
  check("  and the window is not locked", !confined());
  // A drag whose position Wine reports late: the pointer is on the old picture.
  int taken = 0;
  for (int i = 0; i < 40; i++) {
    SetWindowPos(game, 0, 100 + 5 * i, 100 + 5 * i, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
    point_at(300, 40);
    taken |= has_mouse_after(20);
  }
  check("window being dragged: the game never takes the mouse", !taken && !confined());
  check("window dropped, pointer on the picture: it does", has_mouse_after(400) && confined());
  object.mouse->lpVtbl->Unacquire(object.mouse);
  printf("%d failed\n", failures);
  return failures != 0;
}
