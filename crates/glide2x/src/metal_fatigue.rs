//! Fixes for Metal Fatigue under Wine on macOS: random crashes on Apple
//! silicon, and a window that can't be moved.
//!
//! # Crashes
//!
//! The game's sound library, Miles (`MSS32.DLL`), suspends the main thread
//! while it mixes. Wine suspends a thread with a signal, and Rosetta 2 can lose
//! x87 state when a signal arrives between a load and a compare: `30 < 29` then
//! comes out true. In `GlideRendEng.dll` that draws an unused particle, whose
//! colour table pointer was never set, and the game crashes.
//! `examples/x87_signal.c` shows the fault without Wine or a game.
//!
//! * Miles takes a lock instead of suspending the thread, and the game takes
//!   the same lock around its calls into Miles, so the two still never overlap.
//! * If the particle code faults anyway, it goes on with the next particle.
//!
//! Both change import tables or handle an exception in memory only, for the
//! exact files the game ships, and only under Wine on macOS.
//! `GLIDEVK_ROSETTA_FIX=0` turns them off.
//!
//! # Window
//!
//! The game takes the mouse for itself through DirectInput, and takes it back
//! the moment it has focus. Wine then keeps the pointer inside the picture, and
//! its Mac driver locks the window in place meanwhile. So the title bar can't
//! be reached, and a click on it from another app locks the window before it
//! moves. With `GLIDEVK_WINDOWED=1` the game only gets the mouse once the
//! pointer rests on the picture ([`Hover`]).
//!
//! # Changing options
//!
//! When its options change, the game unloads `GlideRendEng.dll`, and with it
//! this library, then loads both again, often elsewhere. Miles, the mouse and
//! the exception handler would still call the old copy, so it stays loaded once
//! any of them can, and each new renderer is looked up again.
#![cfg_attr(not(all(windows, target_arch = "x86")), allow(dead_code))]

/// Identifies one build of a PE file by its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Build {
    timestamp: u32,
    image_size: u32,
}

const MSS32: Build = Build {
    timestamp: 0x361a_70f7,
    image_size: 0x5_7000,
};
const GLIDE_REND_ENG: Build = Build {
    timestamp: 0x38ed_5e85,
    image_size: 0xd_0000,
};
/// `mov eax, [ecx + eax*4]`: reads a particle's colour from its table.
const COLOUR_READ_RVA: usize = 0xfe3d;
const COLOUR_READ: [u8; 3] = [0x8b, 0x04, 0x81];
/// The end of the loop over the particles, which expects the particle system in
/// `ecx` and an empty x87 stack: `mov eax, [esp+14h]; mov edx, [ecx]; inc eax;
/// add ebp, 38h`.
const NEXT_PARTICLE_RVA: usize = 0x1_0025;
const NEXT_PARTICLE: [u8; 10] = [0x8b, 0x44, 0x24, 0x14, 0x8b, 0x11, 0x40, 0x83, 0xc5, 0x38];
/// Where the loop keeps the particle system, from `esp`.
const PARTICLE_SYSTEM_SLOT: usize = 0x18;

const GAME: Build = Build {
    timestamp: 0x38f2_53ba,
    image_size: 0x17_c000,
};
/// The game's pointer to its input object, and the DirectInput mouse in there.
const INPUT_RVA: usize = 0x12_0b24;
const INPUT_MOUSE: usize = 8;

/// How long the pointer has to rest on the picture before the game gets the
/// mouse. Wine reports a dragged window's position late, so for a moment the
/// pointer can seem to be on the picture while it still holds the title bar.
const HOVER_MS: u32 = 150;

/// Tracks since when the pointer has been on the picture.
struct Hover {
    since: Option<((i32, i32), u32)>,
}

impl Hover {
    /// `picture` is the picture's position on screen while the pointer is on
    /// it. True once neither has changed for [`HOVER_MS`].
    fn rests(&mut self, picture: Option<(i32, i32)>, now: u32) -> bool {
        let Some(picture) = picture else {
            self.since = None;
            return false;
        };
        match self.since {
            Some((at, since)) if at == picture => now.wrapping_sub(since) >= HOVER_MS,
            _ => {
                self.since = Some((picture, now));
                false
            }
        }
    }
}

fn u32_at(image: &[u8], offset: usize) -> Option<u32> {
    let bytes = image.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Offset of the PE signature.
fn nt_headers(image: &[u8]) -> Option<usize> {
    let offset = u32_at(image, 0x3c)? as usize;
    (image.get(..2)? == b"MZ" && u32_at(image, offset)? == 0x4550).then_some(offset)
}

fn build_of(image: &[u8]) -> Option<Build> {
    let nt = nt_headers(image)?;
    Some(Build {
        timestamp: u32_at(image, nt + 8)?,
        image_size: u32_at(image, nt + 24 + 56)?,
    })
}

/// Offsets of the import slots of a loaded PE32 image that hold `target`.
fn import_slots(image: &[u8], target: u32) -> Vec<usize> {
    let mut found = Vec::new();
    let Some(mut descriptor) = nt_headers(image)
        .and_then(|nt| u32_at(image, nt + 24 + 104))
        .filter(|&rva| rva != 0)
        .map(|rva| rva as usize)
    else {
        return found;
    };
    // Name and FirstThunk are both zero in the terminating descriptor.
    while let (Some(name), Some(thunks)) = (
        u32_at(image, descriptor + 12),
        u32_at(image, descriptor + 16),
    ) {
        if name == 0 || thunks == 0 {
            break;
        }
        let mut slot = thunks as usize;
        while let Some(value) = u32_at(image, slot).filter(|&value| value != 0) {
            if value == target {
                found.push(slot);
            }
            slot += 4;
        }
        descriptor += 20;
    }
    found
}

#[cfg(all(windows, target_arch = "x86"))]
pub use imp::{install, share_mouse};

/// Nothing to do elsewhere: the game is a 32-bit Windows program.
#[cfg(not(all(windows, target_arch = "x86")))]
#[allow(dead_code)]
pub fn install() {}

#[cfg(all(windows, target_arch = "x86"))]
mod imp {
    use super::*;
    use crate::glidevk_log;
    use core::cell::UnsafeCell;
    use core::ffi::{c_char, c_void, CStr};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
    use std::sync::{Mutex, Once};

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleA(name: *const c_char) -> usize;
        fn GetModuleHandleExA(flags: u32, address: *const c_void, module: *mut usize) -> i32;
        fn GetProcAddress(module: usize, name: *const c_char) -> usize;
        fn VirtualProtect(at: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
        fn GetCurrentThreadId() -> u32;
        fn SuspendThread(thread: isize) -> u32;
        fn ResumeThread(thread: isize) -> u32;
        fn Sleep(milliseconds: u32);
        fn GetTickCount() -> u32;
        fn InitializeCriticalSection(section: *mut CriticalSection);
        fn EnterCriticalSection(section: *mut CriticalSection);
        fn TryEnterCriticalSection(section: *mut CriticalSection) -> i32;
        fn LeaveCriticalSection(section: *mut CriticalSection);
        fn AddVectoredExceptionHandler(
            first: u32,
            handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32,
        ) -> usize;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(point: *mut [i32; 2]) -> i32;
        fn GetClientRect(hwnd: isize, rect: *mut [i32; 4]) -> i32;
        fn ClientToScreen(hwnd: isize, point: *mut [i32; 2]) -> i32;
    }

    /// `CRITICAL_SECTION`, 24 bytes on 32-bit Windows.
    type CriticalSection = [usize; 6];

    struct Lock(UnsafeCell<CriticalSection>);
    // SAFETY: only handed to the critical section functions, after `install`
    // has initialised it.
    unsafe impl Sync for Lock {}

    /// Held while Miles mixes, and while the game is inside a Miles call.
    static LOCK: Lock = Lock(UnsafeCell::new([0; 6]));
    /// Thread that took [`LOCK`] in place of suspending the game, and how often.
    static MIXER: AtomicU32 = AtomicU32::new(0);
    static MIXER_DEPTH: AtomicU32 = AtomicU32::new(0);
    /// Set while Miles opens or closes: it waits for its own threads there, so
    /// it gets the real thread functions.
    static PASS_THROUGH: AtomicBool = AtomicBool::new(false);

    /// Longest Miles waits for the game before it suspends it after all. The
    /// game's calls are far shorter; this only rules out a deadlock.
    const MAX_WAIT_MS: u32 = 50;

    unsafe extern "system" fn suspend(thread: isize) -> u32 {
        let start = GetTickCount();
        while !PASS_THROUGH.load(Ordering::SeqCst) {
            if TryEnterCriticalSection(LOCK.0.get()) != 0 {
                if PASS_THROUGH.load(Ordering::SeqCst) {
                    LeaveCriticalSection(LOCK.0.get());
                    break;
                }
                MIXER.store(GetCurrentThreadId(), Ordering::SeqCst);
                MIXER_DEPTH.fetch_add(1, Ordering::SeqCst);
                return 0;
            }
            if GetTickCount().wrapping_sub(start) >= MAX_WAIT_MS {
                break;
            }
            Sleep(1);
        }
        SuspendThread(thread)
    }

    unsafe extern "system" fn resume(thread: isize) -> u32 {
        // Only the thread that holds the lock can find its own id here.
        if MIXER.load(Ordering::SeqCst) != GetCurrentThreadId() {
            return ResumeThread(thread);
        }
        if MIXER_DEPTH.fetch_sub(1, Ordering::SeqCst) == 1 {
            MIXER.store(0, Ordering::SeqCst);
        }
        LeaveCriticalSection(LOCK.0.get());
        1
    }

    struct Hook {
        name: &'static CStr,
        original: &'static AtomicUsize,
        replacement: usize,
    }

    /// Wrap a Miles function: `locked` ones exclude the mixer, `real` ones run
    /// with Miles' own thread handling.
    macro_rules! wrap {
        ($kind:ident $name:literal ($($arg:ident),*)) => {{
            static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
            unsafe extern "system" fn hook($($arg: usize),*) -> usize {
                let original: unsafe extern "system" fn($(wrap!(@ty $arg)),*) -> usize =
                    core::mem::transmute(ORIGINAL.load(Ordering::SeqCst));
                wrap!(@$kind original($($arg),*))
            }
            Hook {
                name: $name,
                original: &ORIGINAL,
                replacement: hook as *const () as usize,
            }
        }};
        (@ty $arg:ident) => { usize };
        (@locked $call:expr) => {{
            EnterCriticalSection(LOCK.0.get());
            let result = $call;
            LeaveCriticalSection(LOCK.0.get());
            result
        }};
        (@real $call:expr) => {{
            // Taking the lock waits for a mixer that is running now.
            EnterCriticalSection(LOCK.0.get());
            PASS_THROUGH.store(true, Ordering::SeqCst);
            LeaveCriticalSection(LOCK.0.get());
            let result = $call;
            PASS_THROUGH.store(false, Ordering::SeqCst);
            result
        }};
    }

    /// Every Miles function the game calls that touches what the mixer uses.
    /// The CD audio ones are left out: they never did, and can take seconds.
    fn game_hooks() -> [Hook; 14] {
        [
            wrap!(locked c"_AIL_allocate_sample_handle@4"(a)),
            wrap!(locked c"_AIL_release_sample_handle@4"(a)),
            wrap!(locked c"_AIL_init_sample@4"(a)),
            wrap!(locked c"_AIL_start_sample@4"(a)),
            wrap!(locked c"_AIL_end_sample@4"(a)),
            wrap!(locked c"_AIL_sample_status@4"(a)),
            wrap!(locked c"_AIL_set_sample_volume@8"(a, b)),
            wrap!(locked c"_AIL_set_sample_pan@8"(a, b)),
            wrap!(locked c"_AIL_set_sample_file@12"(a, b, c)),
            wrap!(locked c"_AIL_set_named_sample_file@20"(a, b, c, d, e)),
            wrap!(locked c"_AIL_set_digital_master_volume@8"(a, b)),
            wrap!(real c"_AIL_waveOutOpen@16"(a, b, c, d)),
            wrap!(real c"_AIL_waveOutClose@4"(a)),
            wrap!(real c"_AIL_shutdown@0"()),
        ]
    }

    /// The loaded image at `base`.
    unsafe fn image(base: usize) -> &'static [u8] {
        let header = core::slice::from_raw_parts(base as *const u8, 0x1000);
        let size = build_of(header).map_or(0x1000, |build| build.image_size as usize);
        core::slice::from_raw_parts(base as *const u8, size)
    }

    /// Base of a loaded module, if it is the build these fixes were made for.
    unsafe fn module(name: &CStr, build: Build) -> Option<usize> {
        let base = GetModuleHandleA(name.as_ptr());
        (base != 0 && build_of(image(base)) == Some(build)).then_some(base)
    }

    /// Point the import slots at `slots` in the module at `base` to `value`.
    unsafe fn write_slots(base: usize, slots: &[usize], value: usize) -> bool {
        const PAGE_READWRITE: u32 = 4;
        slots.iter().all(|slot| {
            let at = (base + slot) as *mut usize;
            let mut old = 0;
            if VirtualProtect(at.cast(), 4, PAGE_READWRITE, &mut old) == 0 {
                return false;
            }
            (*at.cast::<AtomicUsize>()).store(value, Ordering::SeqCst);
            VirtualProtect(at.cast(), 4, old, &mut old);
            true
        })
    }

    unsafe fn replace_thread_suspension(miles: usize) -> Result<usize, &'static str> {
        let kernel32 = GetModuleHandleA(c"kernel32.dll".as_ptr());
        let slots_of = |name: &CStr| {
            let target = GetProcAddress(kernel32, name.as_ptr());
            import_slots(image(miles), target as u32)
        };
        let (suspends, resumes) = (slots_of(c"SuspendThread"), slots_of(c"ResumeThread"));
        if suspends.is_empty() || resumes.is_empty() {
            return Err("Miles does not import the thread functions");
        }

        InitializeCriticalSection(LOCK.0.get());
        // The order matters: Miles may be mixing on another thread. The game
        // has to take the lock before Miles relies on it, and `resume` has to
        // be there before the first `suspend` that takes it.
        let game = GetModuleHandleA(core::ptr::null());
        let mut hooked = 0;
        for hook in game_hooks() {
            let original = GetProcAddress(miles, hook.name.as_ptr());
            if original == 0 {
                return Err("a Miles function is missing");
            }
            let slots = import_slots(image(game), original as u32);
            hook.original.store(original, Ordering::SeqCst);
            if !write_slots(game, &slots, hook.replacement) {
                return Err("the game's imports are not writable");
            }
            hooked += slots.len();
        }
        if !write_slots(miles, &resumes, resume as *const () as usize)
            || !write_slots(miles, &suspends, suspend as *const () as usize)
        {
            return Err("Miles' imports are not writable");
        }
        Ok(hooked)
    }

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        next: usize,
        address: usize,
    }

    /// A 32-bit `CONTEXT`, naming only what is used here.
    #[repr(C)]
    struct Context {
        flags_and_debug: [u32; 7],
        x87_control: u32,
        x87_status: u32,
        x87_tags: u32,
        x87_rest_and_segments: [u32; 29],
        edi_esi_ebx_edx: [u32; 4],
        ecx: u32,
        eax: u32,
        ebp: u32,
        eip: u32,
        cs: u32,
        eflags: u32,
        esp: u32,
        ss: u32,
        /// The same x87 state again, as `fxsave` lays it out.
        fxsave_control: u16,
        fxsave_status: u16,
        fxsave_tags: u16,
    }
    const _: () = {
        assert!(core::mem::offset_of!(Context, eip) == 0xb8);
        assert!(core::mem::offset_of!(Context, fxsave_control) == 0xcc);
    };

    #[repr(C)]
    struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut Context,
    }

    static COLOUR_READ_AT: AtomicUsize = AtomicUsize::new(0);
    static CAUGHT: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn catch_colour_read(exception: *mut ExceptionPointers) -> i32 {
        const ACCESS_VIOLATION: u32 = 0xc000_0005;
        const CONTINUE_EXECUTION: i32 = -1;
        const CONTINUE_SEARCH: i32 = 0;
        let (record, context) = (&*(*exception).record, &mut *(*exception).context);
        if record.code != ACCESS_VIOLATION
            || context.eip as usize != COLOUR_READ_AT.load(Ordering::Relaxed)
        {
            return CONTINUE_SEARCH;
        }
        context.ecx = *((context.esp as usize + PARTICLE_SYSTEM_SLOT) as *const u32);
        context.eip += (NEXT_PARTICLE_RVA - COLOUR_READ_RVA) as u32;
        // Drop the one value in use. Its register can't be kept: under Rosetta
        // the x87 stack comes back in another order after an exception.
        context.x87_status = 0;
        context.x87_tags = 0xffff;
        context.fxsave_status = 0;
        context.fxsave_tags = 0;
        if CAUGHT.fetch_add(1, Ordering::Relaxed) == 0 {
            glidevk_log("Metal Fatigue: skipped a particle without a colour table");
        }
        CONTINUE_EXECUTION
    }

    /// Watch the particle code of the renderer that is loaded now.
    unsafe fn guard_colour_read(renderer: usize) -> bool {
        COLOUR_READ_AT.store(0, Ordering::Relaxed);
        let code = image(renderer);
        if !code[COLOUR_READ_RVA..].starts_with(&COLOUR_READ)
            || !code[NEXT_PARTICLE_RVA..].starts_with(&NEXT_PARTICLE)
        {
            return false;
        }
        COLOUR_READ_AT.store(renderer + COLOUR_READ_RVA, Ordering::Relaxed);
        true
    }

    /// Keep this library loaded until the game ends.
    fn stay_loaded() {
        const PIN: u32 = 1;
        const FROM_ADDRESS: u32 = 4;
        let mut module = 0;
        // SAFETY: any address in this library identifies it.
        let pinned = unsafe {
            GetModuleHandleExA(
                PIN | FROM_ADDRESS,
                stay_loaded as *const c_void,
                &mut module,
            )
        };
        if pinned == 0 {
            glidevk_log("Metal Fatigue: could not stay loaded");
        }
    }

    /// Whether this is Wine on macOS, where Rosetta runs the game.
    unsafe fn on_macos() -> bool {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr());
        let host_version = GetProcAddress(ntdll, c"wine_get_host_version".as_ptr());
        if host_version == 0 {
            return false;
        }
        let host_version: unsafe extern "C" fn(*mut *const c_char, *mut *const c_char) =
            core::mem::transmute(host_version);
        let (mut system, mut release) = (core::ptr::null(), core::ptr::null());
        host_version(&mut system, &mut release);
        !system.is_null() && CStr::from_ptr(system) == c"Darwin"
    }

    /// Apply the fixes, if this process is Metal Fatigue. Called each time the
    /// game opens Glide, by which time it has loaded both libraries.
    pub fn install() {
        static ONCE: Once = Once::new();
        // SAFETY: every address comes from the loader and is checked against
        // the known builds before use.
        unsafe {
            let Some(renderer) = module(c"GlideRendEng.dll", GLIDE_REND_ENG) else {
                return;
            };
            if !on_macos() || std::env::var("GLIDEVK_ROSETTA_FIX").is_ok_and(|value| value == "0") {
                return;
            }
            let guarded = guard_colour_read(renderer);
            ONCE.call_once(|| {
                stay_loaded();
                let handler = AddVectoredExceptionHandler(1, catch_colour_read) != 0;
                let lock = match module(c"MSS32.DLL", MSS32) {
                    Some(miles) => replace_thread_suspension(miles),
                    None => Err("another version of Miles"),
                };
                glidevk_log(&format!(
                    "Metal Fatigue: Miles lock={lock:?}, particle guard={}",
                    guarded && handler
                ));
            });
        }
    }

    /// Methods of `IDirectInputDevice8A`, which is what Wine hands out for
    /// every version of the interface.
    const DEVICE_METHODS: usize = 32;
    const ACQUIRE: usize = 7;
    /// What `Acquire` returns while another program has the focus. The game
    /// tries again on its next frame.
    const DIERR_OTHERAPPHASPRIO: i32 = 0x8007_0005_u32 as i32;

    /// The mouse's own method table: Wine's, with `Acquire` replaced.
    static MOUSE_METHODS: [AtomicUsize; DEVICE_METHODS] =
        [const { AtomicUsize::new(0) }; DEVICE_METHODS];
    static WINE_ACQUIRE: AtomicUsize = AtomicUsize::new(0);
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static HOVER: Mutex<Hover> = Mutex::new(Hover { since: None });

    /// Where the window's picture is on screen, if the pointer is on it.
    unsafe fn picture_under_pointer(hwnd: isize) -> Option<(i32, i32)> {
        let (mut pointer, mut origin, mut client) = ([0; 2], [0; 2], [0; 4]);
        if GetCursorPos(&mut pointer) == 0
            || GetClientRect(hwnd, &mut client) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
        {
            return None;
        }
        let (x, y) = (pointer[0] - origin[0], pointer[1] - origin[1]);
        ((0..client[2]).contains(&x) && (0..client[3]).contains(&y))
            .then_some((origin[0], origin[1]))
    }

    unsafe extern "system" fn acquire_mouse(device: *mut usize) -> i32 {
        let picture = picture_under_pointer(WINDOW.load(Ordering::Relaxed));
        let rests = HOVER
            .lock()
            .is_ok_and(|mut hover| hover.rests(picture, GetTickCount()));
        if !rests {
            return DIERR_OTHERAPPHASPRIO;
        }
        let acquire: unsafe extern "system" fn(*mut usize) -> i32 =
            core::mem::transmute(WINE_ACQUIRE.load(Ordering::Relaxed));
        acquire(device)
    }

    /// Leave the mouse to the player while the pointer is off the picture, so
    /// they can move the window. For windowed mode only, each time the game
    /// opens Glide on `hwnd`.
    pub fn share_mouse(hwnd: isize) {
        WINDOW.store(hwnd, Ordering::Relaxed);
        // SAFETY: the addresses are those of the one build this accepts, whose
        // input object lives as long as the game. Glide is opened on the
        // thread that uses the mouse, so nothing calls it meanwhile.
        unsafe {
            let game = GetModuleHandleA(core::ptr::null());
            if build_of(image(game)) != Some(GAME) || !on_macos() {
                return;
            }
            let input = *((game + INPUT_RVA) as *const usize);
            let mouse = match input {
                0 => core::ptr::null_mut(),
                input => *((input + INPUT_MOUSE) as *const *mut usize),
            };
            if mouse.is_null() {
                glidevk_log("Metal Fatigue: no mouse to share");
                return;
            }
            let methods = *mouse as *const usize;
            let ours = acquire_mouse as *const () as usize;
            // Look at the method, not the table: a mod may have put its own
            // copy of this table there. Taking that one again would make
            // `acquire_mouse` call itself.
            if *methods.add(ACQUIRE) == ours {
                return;
            }
            stay_loaded();
            for (index, slot) in MOUSE_METHODS.iter().enumerate() {
                slot.store(*methods.add(index), Ordering::Relaxed);
            }
            WINE_ACQUIRE.store(*methods.add(ACQUIRE), Ordering::Relaxed);
            MOUSE_METHODS[ACQUIRE].store(ours, Ordering::Relaxed);
            *mouse = MOUSE_METHODS.as_ptr() as usize;
            glidevk_log("Metal Fatigue: the game takes the mouse only over its picture");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal loaded PE32 image with two imported libraries.
    fn image() -> Vec<u8> {
        let mut image = vec![0u8; 0x400];
        let mut put = |at: usize, value: u32| {
            image[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        put(0, 0x5a4d); // MZ
        put(0x3c, 0x80);
        put(0x80, 0x4550); // PE
        put(0x88, MSS32.timestamp);
        put(0x80 + 24 + 56, MSS32.image_size);
        put(0x80 + 24 + 104, 0x200); // import directory
        for (descriptor, name, thunks) in [(0x200, 0x300, 0x340), (0x214, 0x310, 0x360)] {
            put(descriptor + 12, name);
            put(descriptor + 16, thunks);
        }
        put(0x340, 0x1111);
        put(0x344, 0x2222);
        put(0x360, 0x3333);
        put(0x364, 0x2222);
        image
    }

    #[test]
    fn the_mouse_is_free_until_the_pointer_rests_on_the_picture() {
        let mut hover = Hover { since: None };
        let start = u32::MAX - 100; // the tick count wraps
        let after = |ms: u32| start.wrapping_add(ms);
        assert!(!hover.rests(None, after(0)));
        assert!(!hover.rests(Some((10, 40)), after(10)));
        assert!(!hover.rests(Some((10, 40)), after(9 + HOVER_MS)));
        assert!(hover.rests(Some((10, 40)), after(10 + HOVER_MS)));
        // A window that moves is being dragged.
        assert!(!hover.rests(Some((11, 40)), after(500)));
        assert!(hover.rests(Some((11, 40)), after(500 + HOVER_MS)));
        // Leaving the picture starts over.
        assert!(!hover.rests(None, after(1000)));
        assert!(!hover.rests(Some((11, 40)), after(1001)));
    }

    #[test]
    fn recognises_a_build_by_its_header() {
        assert_eq!(build_of(&image()), Some(MSS32));
        assert_eq!(build_of(&[0; 64]), None);
        assert_eq!(build_of(b"MZ"), None);
    }

    #[test]
    fn finds_import_slots_in_every_library() {
        assert_eq!(import_slots(&image(), 0x2222), [0x344, 0x364]);
        assert_eq!(import_slots(&image(), 0x1111), [0x340]);
        assert!(import_slots(&image(), 0x4444).is_empty());
    }

    #[test]
    fn a_truncated_image_has_no_slots_past_its_end() {
        assert_eq!(import_slots(&image()[..0x350], 0x2222), [0x344]);
        assert!(import_slots(&image()[..0x100], 0x2222).is_empty());
    }
}
