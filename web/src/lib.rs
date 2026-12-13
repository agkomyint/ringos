//! RingOS games in a web page. The page calls `start` once, then `tick` once per 1/60 s with the
//! keys; each tick runs the game until it shows a frame (the VM stops there: `Host::yields`).
//! Plain C exports, no bindings library: the page reads the picture, beeps and saved numbers
//! straight out of the wasm memory.
use std::cell::RefCell;
use std::sync::OnceLock;

use ringvm::{Exit, Host, Program, Vm};

mod canvas;
use canvas::{Canvas, VH, VW};

include!(concat!(env!("OUT_DIR"), "/games.rs"));

/// A game that runs this many `should_quit` checks (65,536 steps each) without a frame is stuck.
const STUCK: u32 = 2000;

fn programs() -> &'static [Program] {
    static P: OnceLock<Vec<Program>> = OnceLock::new();
    P.get_or_init(|| GAMES.iter().map(|(_, b)| Program::from_bytes(b).expect("game bytecode")).collect())
}

#[derive(Default)]
pub struct Web {
    pub screen: Canvas,
    held: u32,
    pressed: u32,
    start: f64,
    now: f64,
    checks: u32,
    pub beep: (i64, i64),
    pub slots: [i64; 32],
    pub saved: bool,
}

impl Web {
    fn text_at(&mut self, x: i64, y: i64, s: &[u8], c: i64, mult: usize) {
        if x < 0 || y < 0 || x >= VW as i64 || y >= VH as i64 {
            return;
        }
        self.screen.text(x as usize, y as usize, s.iter().map(|&b| b as char), c as u8, mult);
    }
}

impl Host for Web {
    fn clear(&mut self, c: i64) {
        self.screen.clear(c as u8);
    }
    fn rect(&mut self, x: i64, y: i64, w: i64, h: i64, c: i64) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = (x.saturating_add(w).min(VW as i64), y.saturating_add(h).min(VH as i64));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.screen.rect(x0 as usize, y0 as usize, (x1 - x0) as usize, (y1 - y0) as usize, c as u8);
    }
    fn pixel(&mut self, x: i64, y: i64, c: i64) {
        self.rect(x, y, 1, 1, c);
    }
    fn text(&mut self, x: i64, y: i64, s: &[u8], c: i64) {
        self.text_at(x, y, s, c, 1);
    }
    fn num(&mut self, x: i64, y: i64, n: i64, c: i64) {
        self.text_at(x, y, n.to_string().as_bytes(), c, 1);
    }
    fn key(&mut self, k: i64) -> bool {
        (0..7).contains(&k) && (self.held | self.pressed) >> k & 1 == 1
    }
    fn frame(&mut self) -> bool {
        self.screen.present();
        true
    }
    fn yields(&self) -> bool {
        true
    }
    fn time(&mut self) -> i64 {
        (self.now - self.start).max(0.0) as i64
    }
    fn width(&mut self) -> i64 {
        VW as i64
    }
    fn height(&mut self) -> i64 {
        VH as i64
    }
    fn should_quit(&mut self) -> bool {
        self.checks += 1;
        self.checks > STUCK
    }
    fn print(&mut self, _s: &str) {}
    fn beep(&mut self, freq: i64, ms: i64) {
        self.beep = (freq.clamp(0, 20_000), ms.clamp(0, 5000));
    }
    fn sprite(&mut self, x: i64, y: i64, data: &[u8], w: i64, scale: i64) {
        self.screen.sprite(x, y, data, w, scale);
    }
    fn textx(&mut self, x: i64, y: i64, s: &[u8], c: i64, mult: i64) {
        self.text_at(x, y, s, c, mult.clamp(1, 8) as usize);
    }
    fn tiles(&mut self, map: &[u8], map_w: i64, sheet: &[u8], tile: i64, sx: i64, sy: i64) {
        self.screen.tiles(map, map_w, sheet, tile, sx, sy);
    }
    fn palette(&mut self, colour: i64, r: i64, g: i64, b: i64) {
        self.screen.set_color(colour as usize, r, g, b);
    }
    fn shake(&mut self, n: i64) {
        let n = n.clamp(0, 16);
        let r = (self.now as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let span = 2 * n as u64 + 1;
        self.screen.shake(((r >> 20) % span) as i64 - n, ((r >> 40) % span) as i64 - n);
    }
    fn load(&mut self, slot: i64) -> i64 {
        self.slots[(slot & 31) as usize]
    }
    fn save(&mut self, slot: i64, value: i64) {
        let i = (slot & 31) as usize;
        if self.slots[i] != value {
            self.slots[i] = value;
            self.saved = true;
        }
    }
}

struct Game {
    vm: Vm<'static>,
    host: Box<Web>,
    error: &'static str,
}

thread_local! {
    static GAME: RefCell<Option<Game>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Game) -> T, none: T) -> T {
    GAME.with(|g| g.borrow_mut().as_mut().map_or(none, f))
}

/// How many games are built in.
#[no_mangle]
pub extern "C" fn count() -> u32 {
    GAMES.len() as u32
}

/// Game `i`'s name: its bytes start at `name_ptr(i)` and run for `name_len(i)`.
#[no_mangle]
pub extern "C" fn name_ptr(i: u32) -> *const u8 {
    GAMES.get(i as usize).map_or(core::ptr::null(), |g| g.0.as_ptr())
}

#[no_mangle]
pub extern "C" fn name_len(i: u32) -> u32 {
    GAMES.get(i as usize).map_or(0, |g| g.0.len() as u32)
}

/// Start game `i`; `now` is the page's clock in milliseconds. false if there is no such game.
/// Fill `slots()` with its saved numbers before the first `tick`.
#[no_mangle]
pub extern "C" fn start(i: u32, seed: u32, now: f64) -> bool {
    let Some(prog) = programs().get(i as usize) else { return false };
    let mut vm = Vm::new(prog, u64::from(seed) | 1);
    vm.start();
    let host = Box::new(Web { start: now, now, ..Web::default() });
    GAME.with(|g| *g.borrow_mut() = Some(Game { vm, host, error: "" }));
    true
}

/// Run until the next frame. `held` and `pressed` are bit masks of the seven buttons (left,
/// right, up, down, A, B, start); `pressed` holds taps since the last tick, so none is missed.
/// 0 = a frame is ready, 1 = the game ended, 2 = it was stopped (stuck), 3 = it failed (see
/// `error_ptr`), 4 = no game.
#[no_mangle]
pub extern "C" fn tick(held: u32, pressed: u32, now: f64) -> u32 {
    with(
        |g| {
            let h = &mut *g.host;
            h.held = held;
            h.pressed = pressed;
            h.now = now;
            h.checks = 0;
            h.beep = (-1, 0);
            match g.vm.resume(h) {
                Ok(Exit::Frame) => 0,
                Ok(Exit::Done) => 1,
                Ok(Exit::Quit) => 2,
                Err(e) => {
                    g.error = e.message();
                    3
                }
            }
        },
        4,
    )
}

/// Pause: move the game's clock on so `time()` does not count the time it was paused.
#[no_mangle]
pub extern "C" fn paused(ms: f64) {
    with(|g| g.host.start += ms, ())
}

/// The picture: VW*VH RGBA pixels.
#[no_mangle]
pub extern "C" fn screen() -> *const u8 {
    with(|g| g.host.screen.rgba.as_ptr(), core::ptr::null())
}

/// The 32 saved numbers (i64 each).
#[no_mangle]
pub extern "C" fn slots() -> *mut i64 {
    with(|g| g.host.slots.as_mut_ptr(), core::ptr::null_mut())
}

/// true once after the game changed a saved number.
#[no_mangle]
pub extern "C" fn take_saved() -> bool {
    with(|g| core::mem::take(&mut g.host.saved), false)
}

/// The last beep asked for in this tick: frequency (-1 = none, 0 = silence) and length in ms.
#[no_mangle]
pub extern "C" fn beep_freq() -> i32 {
    with(|g| g.host.beep.0 as i32, -1)
}

#[no_mangle]
pub extern "C" fn beep_ms() -> i32 {
    with(|g| g.host.beep.1 as i32, 0)
}

#[no_mangle]
pub extern "C" fn error_ptr() -> *const u8 {
    with(|g| g.error.as_ptr(), core::ptr::null())
}

#[no_mangle]
pub extern "C" fn error_len() -> u32 {
    with(|g| g.error.len() as u32, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every built-in game starts and shows frames in the browser host, pressing nothing.
    #[test]
    fn every_game_shows_frames() {
        for i in 0..count() {
            assert!(start(i, 7, 0.0));
            for f in 0..120 {
                let r = tick(if f % 20 == 0 { 1 << 6 } else { 0 }, 0, f as f64 * 16.7);
                assert!(r == 0 || r == 1, "{} returned {r} at frame {f}", GAMES[i as usize].0);
                if r == 1 {
                    break;
                }
            }
        }
    }
}
