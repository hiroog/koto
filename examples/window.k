// A Win32 window drawn by koto: an animated plasma computed pixel by pixel in koto,
// written straight into a GDI DIB section, with GDI text and shapes on top.
// Click: a ripple starts there. Click the button: pause / resume. Close the window to exit.
//
//   koto build examples\window.k --gui -o window.exe     (or run it under the JIT: koto examples\window.k)
//
// Uses: structs passed to Windows by pointer (WNDCLASSEXA, MSG, PAINTSTRUCT, ...) and by
// value (POINT for PtInRect), a koto function as the window procedure (`extern fn` with a
// body, stored in WNDCLASSEXA as a `fn(..)` pointer), constants and hex literals.

// ---------------------------------------------------------------- Win32 types (C layout)
struct POINT { x: i32, y: i32 }
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
struct WNDCLASSEXA {
    cbSize: i32, style: i32,
    lpfnWndProc: fn(i64, i32, i64, i64) -> i64,
    cbClsExtra: i32, cbWndExtra: i32,
    hInstance: i64, hIcon: i64, hCursor: i64, hbrBackground: i64,
    lpszMenuName: *u8, lpszClassName: *u8, hIconSm: i64,
}
struct MSG { hwnd: i64, message: i32, wParam: i64, lParam: i64, time: i32, pt: POINT, lPrivate: i32 }
// rgbReserved[32] is 8 i32 fields: koto has no fixed-size arrays yet
struct PAINTSTRUCT {
    hdc: i64, fErase: i32, rcPaint: RECT, fRestore: i32, fIncUpdate: i32,
    r0: i32, r1: i32, r2: i32, r3: i32, r4: i32, r5: i32, r6: i32, r7: i32,
}
// biPlanes and biBitCount are two u16 in C: one i32 here (planes | bitcount << 16)
struct BITMAPINFOHEADER {
    biSize: i32, biWidth: i32, biHeight: i32, biPlanesBitCount: i32,
    biCompression: i32, biSizeImage: i32, biXPelsPerMeter: i32, biYPelsPerMeter: i32,
    biClrUsed: i32, biClrImportant: i32,
}

const WS_OVERLAPPEDWINDOW: i32 = 0x00CF_0000;
const WS_VISIBLE: i32 = 0x1000_0000;
const CW_USEDEFAULT: i32 = 0x8000_0000;
const CS_HREDRAW: i32 = 2;
const CS_VREDRAW: i32 = 1;
const WM_DESTROY: i32 = 0x0002;
const WM_PAINT: i32 = 0x000F;
const WM_ERASEBKGND: i32 = 0x0014;
const WM_NCCREATE: i32 = 0x0081;
const WM_TIMER: i32 = 0x0113;
const WM_LBUTTONDOWN: i32 = 0x0201;
const GWLP_USERDATA: i32 = -21;
const IDC_ARROW: i64 = 32512;
const SRCCOPY: i32 = 0x00CC_0020;
const TRANSPARENT: i32 = 1;
const NULL_BRUSH: i32 = 5;
const DIB_RGB_COLORS: i32 = 0;
const FW_BOLD: i32 = 700;
const ANTIALIASED_QUALITY: i32 = 4;

extern "kernel32" fn GetModuleHandleA(name: *u8) -> i64;
extern "user32" fn RegisterClassExA(wc: *WNDCLASSEXA) -> i32;
extern "user32" fn AdjustWindowRect(r: *RECT, style: i32, menu: i32) -> i32;
extern "user32" fn CreateWindowExA(ex: i32, cls: *u8, title: *u8, style: i32, x: i32, y: i32, w: i32, h: i32,
                                   parent: i64, menu: i64, inst: i64, param: i64) -> i64;
extern "user32" fn GetMessageA(msg: *MSG, hwnd: i64, min: i32, max: i32) -> i32;
extern "user32" fn TranslateMessage(msg: *MSG) -> i32;
extern "user32" fn DispatchMessageA(msg: *MSG) -> i64;
extern "user32" fn DefWindowProcA(hwnd: i64, msg: i32, w: i64, l: i64) -> i64;
extern "user32" fn PostQuitMessage(code: i32);
extern "user32" fn SetWindowLongPtrA(hwnd: i64, index: i32, value: i64) -> i64;
extern "user32" fn GetWindowLongPtrA(hwnd: i64, index: i32) -> i64;
extern "user32" fn SetTimer(hwnd: i64, id: i64, ms: i32, cb: i64) -> i64;
extern "user32" fn KillTimer(hwnd: i64, id: i64) -> i32;
extern "user32" fn InvalidateRect(hwnd: i64, r: *RECT, erase: i32) -> i32;
extern "user32" fn BeginPaint(hwnd: i64, ps: *PAINTSTRUCT) -> i64;
extern "user32" fn EndPaint(hwnd: i64, ps: *PAINTSTRUCT) -> i32;
extern "user32" fn LoadCursorA(inst: i64, name: i64) -> i64;
extern "user32" fn PtInRect(r: *RECT, p: POINT) -> i32;
extern "user32" fn wsprintfA(buf: *u8, fmt: *u8, a: i32, b: i32, c: i32, d: i32) -> i32; // C varargs: ints only
extern "gdi32" fn CreateCompatibleDC(hdc: i64) -> i64;
extern "gdi32" fn CreateDIBSection(hdc: i64, bmi: *BITMAPINFOHEADER, usage: i32, bits: **i32, section: i64, offset: i32) -> i64;
extern "gdi32" fn SelectObject(hdc: i64, obj: i64) -> i64;
extern "gdi32" fn DeleteObject(obj: i64) -> i32;
extern "gdi32" fn DeleteDC(hdc: i64) -> i32;
extern "gdi32" fn BitBlt(dst: i64, x: i32, y: i32, w: i32, h: i32, src: i64, sx: i32, sy: i32, rop: i32) -> i32;
extern "gdi32" fn SetBkMode(hdc: i64, mode: i32) -> i32;
extern "gdi32" fn SetTextColor(hdc: i64, color: i32) -> i32;
extern "gdi32" fn TextOutA(hdc: i64, x: i32, y: i32, s: *u8, n: i32) -> i32;
extern "gdi32" fn CreateSolidBrush(color: i32) -> i64;
extern "gdi32" fn CreatePen(style: i32, width: i32, color: i32) -> i64;
extern "gdi32" fn GetStockObject(index: i32) -> i64;
extern "gdi32" fn Ellipse(hdc: i64, l: i32, t: i32, r: i32, b: i32) -> i32;
extern "gdi32" fn RoundRect(hdc: i64, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
extern "gdi32" fn CreateFontA(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: i32, underline: i32, strike: i32,
                              charset: i32, outprec: i32, clipprec: i32, quality: i32, pitch: i32, face: *u8) -> i64;
extern fn sin(x: f64) -> f64;
extern fn strlen(s: *u8) -> i64;

// ---------------------------------------------------------------- the program's state
// One App lives on the heap; the window keeps its address (GWLP_USERDATA), because
// the window procedure is called by Windows and koto has no global variables.
struct App {
    width: i32, height: i32,
    memdc: i64,          // memory DC holding the DIB section
    pixels: *i32,        // the DIB's pixels, 0x00RRGGBB, top-down rows
    wave: *i32,          // 1024-entry sine table, 0..255
    frame: i32, paused: bool,
    cx: i32, cy: i32, click_frame: i32,   // ripple centre and start
    button: *RECT, ps: *PAINTSTRUCT, text: *u8,
    font: i64, small: i64,
    render_us: i32,      // last render time in microseconds
}

// COLORREF for GDI is 0x00BBGGRR
inline fn rgb(r: i32, g: i32, b: i32) -> i32 { r | (g << 8) | (b << 16) }

// The plasma: four sine waves over x, y, x+y and the distance to the last click.
fn render(app: *App) {
    let w = app[0].width;
    let h = app[0].height;
    let t = app[0].frame;
    let s = app[0].wave;
    let cx = app[0].cx;
    let cy = app[0].cy;
    let age = t - app[0].click_frame;
    let amp = max(256 - age * 2, 0);                // the ripple fades out over ~2 s
    for y in 0..h {
        let row = app[0].pixels + y * w;
        let sy = s[(y * 3 + t * 2) & 1023] + s[(y * 2 - t * 3) & 1023];
        let dy = y - cy;
        for x in 0..w {
            let dx = x - cx;
            let d = (sqrt((dx * dx + dy * dy) as f32) * 12.0) as i32;   // distance, in table steps (12 per pixel)
            let ripple = (s[(d - age * 24) & 1023] - 128) * amp / 256 * 2;
            let v = sy + s[(x * 2 + t) & 1023] + s[(x + y + t * 4) & 1023] + ripple;
            let r = s[(v + t * 2) & 1023];
            let g = s[(v * 2 + 340) & 1023] * 3 / 4;
            let b = s[(v + 680 - t) & 1023];
            row[x] = (r << 16) | (g << 8) | b;
        }
    }
}

fn text(hdc: i64, x: i32, y: i32, s: *u8) {
    TextOutA(hdc, x, y, s, strlen(s) as i32);
}

// GDI on top of the pixels, into the same memory DC
fn overlay(app: *App) {
    let dc = app[0].memdc;
    SetBkMode(dc, TRANSPARENT);
    let old_font = SelectObject(dc, app[0].font);
    SetTextColor(dc, rgb(0, 0, 0));
    text(dc, 22, 18, "koto + Win32 GDI");
    SetTextColor(dc, rgb(255, 255, 255));
    text(dc, 20, 16, "koto + Win32 GDI");

    SelectObject(dc, app[0].small);
    let buf = app[0].text;
    wsprintfA(buf, "frame %d    render %d.%03d ms    %d px", app[0].frame, app[0].render_us / 1000, app[0].render_us % 1000,
              app[0].width * app[0].height);
    SetTextColor(dc, rgb(255, 255, 255));
    text(dc, 22, 62, buf);

    // the button
    let r = app[0].button;
    let brush = CreateSolidBrush(if app[0].paused { rgb(200, 60, 60) } else { rgb(30, 30, 40) });
    let pen = CreatePen(0, 2, rgb(255, 255, 255));
    let old_brush = SelectObject(dc, brush);
    let old_pen = SelectObject(dc, pen);
    RoundRect(dc, r[0].left, r[0].top, r[0].right, r[0].bottom, 14, 14);
    text(dc, r[0].left + 18, r[0].top + 8, if app[0].paused { "RESUME" } else { "PAUSE" });

    // a ring around the last click, growing as the ripple spreads
    let age = app[0].frame - app[0].click_frame;
    if age < 120 {
        SelectObject(dc, GetStockObject(NULL_BRUSH));
        let rad = 8 + age * 2;
        Ellipse(dc, app[0].cx - rad, app[0].cy - rad, app[0].cx + rad, app[0].cy + rad);
    }
    SelectObject(dc, old_brush);
    SelectObject(dc, old_pen);
    SelectObject(dc, old_font);
    DeleteObject(brush);
    DeleteObject(pen);
}

fn draw(app: *App) {
    let t0 = clock();
    render(app);
    app[0].render_us = ((clock() - t0) * 1000000.0) as i32;
    overlay(app);
}

// ---------------------------------------------------------------- the window procedure
// Windows calls this (C calling convention) for every message to the window.
extern fn wndproc(hwnd: i64, msg: i32, wp: i64, lp: i64) -> i64 {
    if msg == WM_NCCREATE {
        // CREATESTRUCT's first field is the last argument of CreateWindowExA: our App
        let cs = lp as *i64;
        SetWindowLongPtrA(hwnd, GWLP_USERDATA, cs[0]);
        return DefWindowProcA(hwnd, msg, wp, lp);
    }
    let app = GetWindowLongPtrA(hwnd, GWLP_USERDATA) as *App;
    if app as i64 == 0 {
        return DefWindowProcA(hwnd, msg, wp, lp);
    }
    if msg == WM_TIMER {
        if !app[0].paused {
            app[0].frame += 1;
            draw(app);
            InvalidateRect(hwnd, 0 as *RECT, 0);
        }
        return 0;
    }
    if msg == WM_PAINT {
        let ps = app[0].ps;
        let hdc = BeginPaint(hwnd, ps);
        BitBlt(hdc, 0, 0, app[0].width, app[0].height, app[0].memdc, 0, 0, SRCCOPY);
        EndPaint(hwnd, ps);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1; // the whole client area is painted by WM_PAINT: no flicker
    }
    if msg == WM_LBUTTONDOWN {
        let p = POINT { x: (lp & 0xFFFF) as i32, y: ((lp >> 16) & 0xFFFF) as i32 };
        if PtInRect(app[0].button, p) != 0 {          // POINT goes by value, in one register
            app[0].paused = !app[0].paused;
        } else {
            app[0].cx = p.x;
            app[0].cy = p.y;
            app[0].click_frame = app[0].frame;
        }
        draw(app);
        InvalidateRect(hwnd, 0 as *RECT, 0);
        return 0;
    }
    if msg == WM_DESTROY {
        KillTimer(hwnd, 1);
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcA(hwnd, msg, wp, lp)
}

fn main() -> i64 {
    let w: i32 = 720;
    let h: i32 = 405;
    let inst = GetModuleHandleA(0 as *u8);

    let app = alloc::<App>(1);
    app[0].width = w;
    app[0].height = h;
    app[0].cx = w * 2 / 3;
    app[0].cy = h / 2;
    app[0].click_frame = -1000;
    app[0].wave = alloc::<i32>(1024);
    for i in 0..1024 {
        app[0].wave[i] = ((sin(i as f64 * 6.283185307179586 / 1024.0) + 1.0) * 127.5) as i32;
    }
    app[0].button = alloc::<RECT>(1);
    app[0].button[0] = RECT { left: 20, top: h - 64, right: 140, bottom: h - 24 };
    app[0].ps = alloc::<PAINTSTRUCT>(1);
    app[0].text = alloc::<u8>(256);
    app[0].font = CreateFontA(40, 0, 0, 0, FW_BOLD, 0, 0, 0, 0, 0, 0, ANTIALIASED_QUALITY, 0, "Segoe UI");
    app[0].small = CreateFontA(20, 0, 0, 0, FW_BOLD, 0, 0, 0, 0, 0, 0, ANTIALIASED_QUALITY, 0, "Consolas");

    // a 32-bit top-down DIB section: koto writes its pixels, GDI draws into it too
    let bmi = alloc::<BITMAPINFOHEADER>(1);
    bmi[0].biSize = size_of::<BITMAPINFOHEADER>();
    bmi[0].biWidth = w;
    bmi[0].biHeight = -h;                       // negative: rows top to bottom
    bmi[0].biPlanesBitCount = 1 | (32 << 16);   // planes = 1, 32 bits per pixel
    let bits = alloc::<*i32>(1);
    app[0].memdc = CreateCompatibleDC(0);
    let dib = CreateDIBSection(app[0].memdc, bmi, DIB_RGB_COLORS, bits, 0, 0);
    if dib == 0 {
        return 1;
    }
    app[0].pixels = bits[0];
    let old_bitmap = SelectObject(app[0].memdc, dib);
    draw(app);

    let wc = alloc::<WNDCLASSEXA>(1);
    wc[0].cbSize = size_of::<WNDCLASSEXA>();
    wc[0].style = CS_HREDRAW | CS_VREDRAW;
    wc[0].lpfnWndProc = wndproc;                // a koto function, called by Windows
    wc[0].hInstance = inst;
    wc[0].hCursor = LoadCursorA(0, IDC_ARROW);
    wc[0].lpszClassName = "koto_window";
    if RegisterClassExA(wc) & 0xFFFF == 0 {     // returns an ATOM (u16)
        return 2;
    }

    // window size for a w x h client area
    let r = alloc::<RECT>(1);
    r[0] = RECT { left: 0, top: 0, right: w, bottom: h };
    AdjustWindowRect(r, WS_OVERLAPPEDWINDOW, 0);
    let hwnd = CreateWindowExA(0, "koto_window", "koto - Win32 window", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                               CW_USEDEFAULT, CW_USEDEFAULT, r[0].right - r[0].left, r[0].bottom - r[0].top,
                               0, 0, inst, app as i64);
    if hwnd == 0 {
        return 3;
    }
    SetTimer(hwnd, 1, 16, 0);

    let msg = alloc::<MSG>(1);
    while GetMessageA(msg, 0, 0, 0) > 0 {
        TranslateMessage(msg);
        DispatchMessageA(msg);
    }

    SelectObject(app[0].memdc, old_bitmap);
    DeleteObject(dib);
    DeleteDC(app[0].memdc);
    DeleteObject(app[0].font);
    DeleteObject(app[0].small);
    msg[0].wParam   // the code given to PostQuitMessage
}
