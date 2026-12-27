// A small game with Direct3D 11.
//
//   koto build examples\swarm.k --gui -o swarm.exe     (or run it under the JIT: koto examples\swarm.k)
//   swarm.exe 20000                                   (20000 enemies from the start)
//
// W A S D or the arrow keys move, V turns vsync on and off, R starts again, Esc quits.
// The title bar shows the average frame time over the last half second.
//
// The files: swarm_world.k is the game without a window, with the enemies in swarm_crowd.k; swarm_draw.k is Direct3D; and this
// one is the window, the keys, and how the world looks.

use "swarm_world.k";
use "swarm_crowd.k";
use "swarm_draw.k" as draw;
use "swarm_win32.k" from "windows.h", "d3d11.h", "string.h";

const KEYS: i32 = 256;                              // virtual key codes; those of the letters are 'A' to 'Z'

static mut world: World;
static mut at_start: i32 = 100;                     // enemies
static mut keys: [bool; KEYS];                      // by virtual key code: is it down?
static mut minimized: bool;
static mut vsync: bool = true;

struct Stats { since: f64, frames: i32, longest: f64, update: f64, draw: f64 }
static mut stats: Stats;
static mut last_frame: f64;

// ---------------------------------------------------------------- how things look
// the boxes of this frame
struct Boxes { all: [draw::Box], count: i64 }

inline fn add(b: *Boxes, box: draw::Box) {
    b.all[b.count] = box;
    b.count += 1;
}

fn draw_ground(b: *Boxes) {
    let edge = HALF + 0.5;
    add(b, draw::Box { at: draw::vec3(0.0, -0.5, 0.0), half: draw::vec3(HALF, 0.5, HALF), face_z: 1.0, color: 0x0068_5040, .. });
    for s in [-edge, edge] {
        add(b, draw::Box { at: draw::vec3(s, 0.2, 0.0), half: draw::vec3(0.5, 0.7, HALF + 1.0), face_z: 1.0, color: 0xFF90_6858, .. });
        add(b, draw::Box { at: draw::vec3(0.0, 0.2, s), half: draw::vec3(HALF, 0.7, 0.5), face_z: 1.0, color: 0xFF90_6858, .. });
    }
}

fn draw_player(b: *Boxes, p: Player) {
    let body = draw::Box { at: draw::vec3(p.x, 0.6, p.z), half: draw::vec3(0.4, 0.6, 0.4), face_x: p.face_x, face_z: p.face_z, color: 0xFFF0_C850 };
    let mut gun = body;
    gun.at = draw::vec3(p.x + p.face_x * 0.6, 0.7, p.z + p.face_z * 0.6);
    gun.half = draw::vec3(0.12, 0.12, 0.4);
    gun.color = 0xFFFF_FFFF;
    add(b, body);
    add(b, gun);
}

// only those that the camera sees; they look at the player, who is where the camera is
fn draw_enemies(b: *Boxes, c: *Crowd, camera_x: f32, camera_z: f32) {
    let e = c.now;
    let wide = draw::sees_x() + 1.0;
    let n = c.count;
    for x in e.x[..n], z in e.z[..n], speed in e.speed[..n] {
        let dx = x - camera_x;
        let dz = z - camera_z;
        if abs(dx) < wide && dz > draw::SEES_BACK - 1.0 && dz < draw::SEES_FRONT + 1.0 {
            let near = -1.0 / sqrt(max(dx * dx + dz * dz, 0.0001));
            // the fast ones are more yellow
            let green = ((speed - 2.5) * 60.0 + 40.0) as u32;
            add(b, draw::Box {
                at: draw::vec3(x, 0.4, z), half: draw::vec3(0.3, 0.4, 0.3), face_x: dx * near, face_z: dz * near,
                color: 0xFF30_00E0 | green << 8,
            });
        }
    }
}

fn draw_world() {
    let mut b = Boxes { all: draw::begin(), count: 0 };
    draw_ground(&b);
    draw_enemies(&b, &world.crowd, world.player.x, world.player.z);
    draw_player(&b, world.player);
    draw::finish(b.count, world.player.x, world.player.z, vsync);
}

// ---------------------------------------------------------------- the window
// 1, 0 or -1: which of two opposite directions is wanted, by either of two keys each
fn axis(plus: i32, plus2: i32, minus: i32, minus2: i32) -> f32 {
    (if keys[plus] || keys[plus2] { 1.0 } else { 0.0 }) - (if keys[minus] || keys[minus2] { 1.0 } else { 0.0 })
}

fn show_stats(hwnd: HWND, now: f64) {
    let n = stats.frames as f64;
    let seconds = now - stats.since;
    let mut text: [u8; 200] = [0; 200];
    format(text[..], "koto swarm - {:.2} ms ({:.0} fps, longest {:.2} ms) - {} enemies: update {:.1} us - draw calls {:.1} us - vsync {}",
           seconds / n * 1000.0, n / seconds, stats.longest * 1000.0, world.crowd.count,
           stats.update / n * 1000000.0, stats.draw / n * 1000000.0, if vsync { "on" } else { "off" });
    print(&text[0]);
    SetWindowTextA(hwnd, &text[0]);
    stats = Stats { since: now, .. };
}

fn frame(hwnd: HWND) {
    let now = clock();
    let elapsed = now - last_frame;
    last_frame = now;
    let dt = min(elapsed, 0.05) as f32;             // no jump after the window was dragged

    let input = Input { x: axis('D', VK_RIGHT, 'A', VK_LEFT), z: axis('W', VK_UP, 'S', VK_DOWN) };
    let t0 = clock();
    step(&world, input, dt);
    let t1 = clock();
    draw_world();                                   // with vsync, the wait for the screen is in here
    let t2 = clock();

    stats.frames += 1;
    stats.longest = max(stats.longest, elapsed);
    stats.update += t1 - t0;
    stats.draw += t2 - t1;
    if now - stats.since > 0.5 { show_stats(hwnd, now); }
}

fn number(s: [u8]) -> Option<i32> {
    if s.len == 0 || s.len > 6 { return None; }
    let mut n = 0;
    for c in s {
        if c < '0' || c > '9' { return None; }
        n = n * 10 + (c - '0') as i32;
    }
    Some(n)
}

extern fn wndproc(hwnd: HWND, msg: u32, wp: u64, lp: i64) -> i64 {
    match msg {
        WM_SIZE => {
            let w = lp as u16 as i32;
            let h = (lp >> 16) as u16 as i32;
            minimized = w == 0 || h == 0;
            // the first WM_SIZE comes before the swap chain exists
            if draw::ready() && !minimized {
                draw::resize(w, h);
                frame(hwnd);
            }
            0
        }
        WM_KEYDOWN => {
            if wp == VK_ESCAPE { DestroyWindow(hwnd); }
            if wp == 'V' && !keys[wp] { vsync = !vsync; }
            if wp == 'R' && !keys[wp] { start(&world, at_start); }
            keys[wp & 255] = true;
            0
        }
        WM_KEYUP => {
            keys[wp & 255] = false;
            0
        }
        WM_KILLFOCUS => {                    // the key-up messages go to another window
            keys = [false; KEYS];
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcA(hwnd, msg, wp, lp),
    }
}

fn main() -> i64 {
    let given = args();
    if given.len > 0 {
        let Some(n) = number(given[0]) else { return 3; };
        at_start = n;
    }
    let inst = GetModuleHandleA(null);
    let wc = WNDCLASSEXA {
        cbSize: size_of::<WNDCLASSEXA>(), lpfnWndProc: wndproc, hInstance: inst,
        hCursor: LoadCursorA(null, IDC_ARROW as *u8), lpszClassName: "koto_swarm", ..
    };
    if RegisterClassExA(&wc) == 0 { return 1; }
    let r = RECT { right: 1120, bottom: 700, .. };
    AdjustWindowRect(&r, WS_OVERLAPPEDWINDOW, 0);
    let hwnd = CreateWindowExA(0, "koto_swarm", "koto swarm", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                               CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, null, null, inst, null);
    if hwnd == null { return 2; }
    draw::init(hwnd, 1120, 700);
    start(&world, at_start);
    last_frame = clock();
    stats.since = last_frame;

    let mut msg = MSG { .. };
    while msg.message != WM_QUIT {
        if PeekMessageA(&msg, null, 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageA(&msg);
        } else if minimized {
            Sleep(20);
        } else {
            frame(hwnd);
        }
    }
    draw::close();
    msg.wParam as i64
}
