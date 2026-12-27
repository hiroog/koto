// A small game with Direct3D 11: thousands of enemies run to you; how long can you get away?
//
//   koto build examples\swarm.k --gui -o swarm.exe     (or run it under the JIT: koto examples\swarm.k)
//   swarm.exe 20000                                   (20000 enemies from the start)
//   swarm.exe 0 alone                                 (it plays alone)
//
// W A S D or the arrow keys move; you shoot by yourself, at the closest enemy. Space blasts everyone around you away, once in
// 10 seconds. The more enemies fall, the higher the level, and the more bullets there are. V turns vsync on and off, R starts again, Esc quits.
// The title bar shows the average frame time over the last half second.
//
// The files: swarm_world.k is the game without a window, with the enemies in swarm_crowd.k; swarm_draw.k is Direct3D; and this
// one is the window, the keys, and how the world looks.

use "swarm_world.k";
use "swarm_crowd.k";
use "swarm_draw.k" as draw;
use "swarm_text.k";
use "swarm_win32.k" from "windows.h", "d3d11.h", "string.h";

const KEYS: i32 = 256;                              // virtual key codes; those of the letters are 'A' to 'Z'

static mut world: World;
static mut at_start: i32 = 30;                      // enemies
static mut keys: [bool; KEYS];                      // by virtual key code: is it down?
static mut alone: bool;                             // nobody plays: see `play_alone`
static mut minimized: bool;
static mut vsync: bool = true;

struct Stats { since: f64, frames: i32, longest: f64, update: f64, draw: f64 }
static mut stats: Stats;
static mut last_frame: f64;

// ---------------------------------------------------------------- how things look
// the boxes of this frame
struct Boxes { all: [draw::Box], count: i64 }

inline fn add(b: *Boxes, box: draw::Box) {
    if b.count < b.all.len {
        b.all[b.count] = box;
        b.count += 1;
    }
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
    if p.health <= 0.0 { return; }
    // red while it is hurt
    let color = if p.hurt < 0.1 { 0xFF40_40FF } else { 0xFFF0_C850 };
    let body = draw::Box { at: draw::vec3(p.x, 0.6, p.z), half: draw::vec3(0.4, 0.6, 0.4), face_x: p.face_x, face_z: p.face_z, color: color };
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
    for x in e.x[..n], z in e.z[..n], speed in e.speed[..n], life in e.life[..n] {
        let dx = x - camera_x;
        let dz = z - camera_z;
        if abs(dx) < wide && dz > draw::SEES_BACK - 1.0 && dz < draw::SEES_FRONT + 1.0 {
            let near = -1.0 / sqrt(max(dx * dx + dz * dz, 0.0001));
            // the fast ones are more yellow, and those that need more bullets are more violet and larger
            let green = ((speed - 2.5) * 60.0 + 40.0) as u32;
            let blue = min(life * 40.0, 255.0) as u32;
            let size = min(0.28 + life * 0.02, 0.4);
            add(b, draw::Box {
                at: draw::vec3(x, size * 1.3, z), half: draw::vec3(size, size * 1.3, size), face_x: dx * near, face_z: dz * near,
                color: 0xFF00_00E0 | green << 8 | blue << 16,
            });
        }
    }
}

fn draw_bullets(b: *Boxes) {
    for s in world.bullets {
        let v = 1.0 / BULLET_SPEED;
        add(b, draw::Box {
            at: draw::vec3(s.x, 0.6, s.z), half: draw::vec3(0.07, 0.07, 0.3), face_x: s.vx * v, face_z: s.vz * v, color: 0xFF80_FFFF,
        });
    }
    for s in world.sparks {
        let size = min(s.left * 0.3, 0.12);
        add(b, draw::Box { at: draw::vec3(s.x, s.y, s.z), half: draw::vec3(size, size, size), face_z: 1.0, color: 0xFF30_90FF, .. });
    }
    // the blast: a ring that grows for a third of a second
    let since = BLAST_WAIT - world.player.blast;
    if since < 0.33 && world.time > since {
        let r = BLAST_RADIUS * since * 3.0;
        for k in 0..64 {
            let way = turned(k);
            add(b, draw::Box {
                at: draw::vec3(world.player.x + way.x * r, 0.5, world.player.z + way.z * r), half: draw::vec3(r * 0.05, 0.1, 0.12),
                face_x: way.x, face_z: way.z, color: 0xFFFF_FFC0,
            });
        }
    }
}

// (0, 1), turned by k 64ths of a circle
fn turned(k: i32) -> Way {
    let mut way = Way { x: 0.0, z: 1.0 };
    for i in 0..k { way = Way { x: way.x * 0.995185 + way.z * 0.098017, z: way.z * 0.995185 - way.x * 0.098017 }; }
    way
}

// ---------------------------------------------------------------- on the screen
// a rectangle; `x` and `y` are its lower left corner
fn rectangle(b: *Boxes, x: f32, y: f32, w: f32, h: f32, z: f32, color: u32) {
    add(b, draw::Box { at: draw::vec3(x + w * 0.5, y + h * 0.5, z), half: draw::vec3(w * 0.5, h * 0.5, 0.1), face_z: 1.0, color: color, .. });
}

// `dot` is the size of a dot: a letter has 3 x 5 of them, and there is one between two letters
fn write(b: *Boxes, text: [u8], x: f32, y: f32, dot: f32, color: u32) {
    for c in text, i in 0.. {
        let dots = letter(c);
        for k in 0..15 {
            if dots >> (14 - k) as u32 & 1 == 1 {
                rectangle(b, x + (i * 4 + k % 3) as f32 * dot, y + (4 - k / 3) as f32 * dot, dot, dot, 1.0, color);
            }
        }
    }
}
inline fn width_of(text: [u8], dot: f32) -> f32 { (text.len * 4 - 1) as f32 * dot }

// how full something is, from 0 to 1
fn bar(b: *Boxes, x: f32, y: f32, w: f32, full: f32, color: u32) {
    rectangle(b, x, y, w * max(min(full, 1.0), 0.0), 2.0, 1.0, color);
    rectangle(b, x - 0.4, y - 0.4, w + 0.8, 2.8, 2.0, 0xFF20_1810);
}

fn draw_glass(b: *Boxes) {
    let side = draw::glass_x();
    let white = 0xFFFF_FFFFu32;
    let mut line = Vec<u8>::with_capacity(64);
    defer free(line.ptr);
    let seconds = world.time as i32;
    line.format("TIME {}:{:02}", seconds / 60, seconds % 60);
    write(b, line[..], -side + 3.0, 43.0, 0.8, white);
    line.len = 0;
    line.format("LEVEL {}", world.level);
    write(b, line[..], -width_of(line[..], 0.8) * 0.5, 43.0, 0.8, white);
    line.len = 0;
    line.format("KILLS {}", world.kills);
    write(b, line[..], side - 3.0 - width_of(line[..], 0.8), 43.0, 0.8, white);

    let p = world.player;
    bar(b, -25.0, -45.5, 50.0, p.health / PLAYER_HEALTH, 0xFF40_40E0);
    bar(b, -25.0, -49.0, 50.0, 1.0 - p.blast / BLAST_WAIT, if p.blast <= 0.0 { 0xFFFF_FFC0 } else { 0xFF90_7040 });
    if over(&world) {
        rectangle(b, -40.0, -7.0, 80.0, 28.0, 2.0, 0xFF20_1810);
        write(b, "GAME OVER", -width_of("GAME OVER", 2.0) * 0.5, 8.0, 2.0, 0xFF50_50FF);
        write(b, "R: PLAY AGAIN", -width_of("R: PLAY AGAIN", 1.0) * 0.5, -4.0, 1.0, white);
    }
}

fn draw_world() {
    let mut b = Boxes { all: draw::begin(), count: 0 };
    draw_ground(&b);
    draw_player(&b, world.player);
    draw_bullets(&b);
    draw_enemies(&b, &world.crowd, world.player.x, world.player.z);
    let in_world = b.count;
    draw_glass(&b);
    draw::finish(b.count, b.count - in_world, world.player.x, world.player.z, vsync);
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

    let t0 = clock();
    let input = if alone { play_alone(&world) } else {
        Input { x: axis('D', VK_RIGHT, 'A', VK_LEFT), z: axis('W', VK_UP, 'S', VK_DOWN), blast: keys[VK_SPACE] }
    };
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
        alone = given.len > 1 && given[1] == "alone";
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
