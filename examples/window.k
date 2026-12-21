// A Win32 window drawn by koto: an animated plasma computed pixel by pixel in koto,
// written straight into a GDI DIB section, with GDI text and shapes on top.
// Click: a ripple starts there. Click the button: pause / resume. Close the window to exit.
//
//   koto build examples\window.k --gui -o window.exe     (or run it under the JIT: koto examples\window.k)
//
// Uses: Win32 structs declared exactly as in C (u16 / u32 fields, fixed-size arrays),
// passed by address (`&wc`, `&app.ps`) and by value (POINT for PtInRect), a koto function
// as the window procedure (`extern fn` with a body, stored in WNDCLASSEXA as a `fn(..)`
// pointer), field access through pointers (`app.frame`), constants and hex literals.

// ---------------------------------------------------------------- Win32 types (C layout)
struct POINT { x: i32, y: i32 }
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
struct WNDCLASSEXA {
    cbSize: u32, style: u32,
    lpfnWndProc: fn(i64, u32, u64, i64) -> i64,
    cbClsExtra: i32, cbWndExtra: i32,
    hInstance: i64, hIcon: i64, hCursor: i64, hbrBackground: i64,
    lpszMenuName: *u8, lpszClassName: *u8, hIconSm: i64,
}
struct CREATESTRUCTA {
    lpCreateParams: i64, hInstance: i64, hMenu: i64, hwndParent: i64,
    cy: i32, cx: i32, y: i32, x: i32, style: i32,
    lpszName: *u8, lpszClass: *u8, dwExStyle: u32,
}
struct MSG { hwnd: i64, message: u32, wParam: u64, lParam: i64, time: u32, pt: POINT, lPrivate: u32 }
struct PAINTSTRUCT { hdc: i64, fErase: i32, rcPaint: RECT, fRestore: i32, fIncUpdate: i32, rgbReserved: [u8; 32] }
struct BITMAPINFOHEADER {
    biSize: u32, biWidth: i32, biHeight: i32, biPlanes: u16, biBitCount: u16,
    biCompression: u32, biSizeImage: u32, biXPelsPerMeter: i32, biYPelsPerMeter: i32,
    biClrUsed: u32, biClrImportant: u32,
}

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const CW_USEDEFAULT: i32 = 0x8000_0000;
const CS_HREDRAW: u32 = 2;
const CS_VREDRAW: u32 = 1;
const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_NCCREATE: u32 = 0x0081;
const WM_TIMER: u32 = 0x0113;
const WM_LBUTTONDOWN: u32 = 0x0201;
const GWLP_USERDATA: i32 = -21;
const IDC_ARROW: i64 = 32512;
const SRCCOPY: u32 = 0x00CC_0020;
const TRANSPARENT: i32 = 1;
const NULL_BRUSH: i32 = 5;
const DIB_RGB_COLORS: u32 = 0;
const BI_RGB: u32 = 0;
const FW_BOLD: i32 = 700;
const ANTIALIASED_QUALITY: u32 = 4;

extern "kernel32" fn GetModuleHandleA(name: *u8) -> i64;
extern "user32" fn RegisterClassExA(wc: *WNDCLASSEXA) -> u16;
extern "user32" fn AdjustWindowRect(r: *RECT, style: u32, menu: i32) -> i32;
extern "user32" fn CreateWindowExA(ex: u32, cls: *u8, title: *u8, style: u32, x: i32, y: i32, w: i32, h: i32,
                                   parent: i64, menu: i64, inst: i64, param: i64) -> i64;
extern "user32" fn GetMessageA(msg: *MSG, hwnd: i64, min: u32, max: u32) -> i32;
extern "user32" fn TranslateMessage(msg: *MSG) -> i32;
extern "user32" fn DispatchMessageA(msg: *MSG) -> i64;
extern "user32" fn DefWindowProcA(hwnd: i64, msg: u32, w: u64, l: i64) -> i64;
extern "user32" fn PostQuitMessage(code: i32);
extern "user32" fn SetWindowLongPtrA(hwnd: i64, index: i32, value: i64) -> i64;
extern "user32" fn GetWindowLongPtrA(hwnd: i64, index: i32) -> i64;
extern "user32" fn SetTimer(hwnd: i64, id: u64, ms: u32, cb: i64) -> u64;
extern "user32" fn KillTimer(hwnd: i64, id: u64) -> i32;
extern "user32" fn InvalidateRect(hwnd: i64, r: *RECT, erase: i32) -> i32;
extern "user32" fn BeginPaint(hwnd: i64, ps: *PAINTSTRUCT) -> i64;
extern "user32" fn EndPaint(hwnd: i64, ps: *PAINTSTRUCT) -> i32;
extern "user32" fn LoadCursorA(inst: i64, name: i64) -> i64;
extern "user32" fn PtInRect(r: *RECT, p: POINT) -> i32;
extern "user32" fn wsprintfA(buf: *u8, fmt: *u8, a: i32, b: i32, c: i32, d: i32) -> i32; // C varargs: ints only
extern "gdi32" fn CreateCompatibleDC(hdc: i64) -> i64;
extern "gdi32" fn CreateDIBSection(hdc: i64, bmi: *BITMAPINFOHEADER, usage: u32, bits: **u32, section: i64, offset: u32) -> i64;
extern "gdi32" fn SelectObject(hdc: i64, obj: i64) -> i64;
extern "gdi32" fn DeleteObject(obj: i64) -> i32;
extern "gdi32" fn DeleteDC(hdc: i64) -> i32;
extern "gdi32" fn BitBlt(dst: i64, x: i32, y: i32, w: i32, h: i32, src: i64, sx: i32, sy: i32, rop: u32) -> i32;
extern "gdi32" fn SetBkMode(hdc: i64, mode: i32) -> i32;
extern "gdi32" fn SetTextColor(hdc: i64, color: u32) -> u32;
extern "gdi32" fn TextOutA(hdc: i64, x: i32, y: i32, s: *u8, n: i32) -> i32;
extern "gdi32" fn CreateSolidBrush(color: u32) -> i64;
extern "gdi32" fn CreatePen(style: i32, width: i32, color: u32) -> i64;
extern "gdi32" fn GetStockObject(index: i32) -> i64;
extern "gdi32" fn Ellipse(hdc: i64, l: i32, t: i32, r: i32, b: i32) -> i32;
extern "gdi32" fn RoundRect(hdc: i64, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
extern "gdi32" fn CreateFontA(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32,
                              charset: u32, outprec: u32, clipprec: u32, quality: u32, pitch: u32, face: *u8) -> i64;
extern fn sin(x: f64) -> f64;
extern fn strlen(s: *u8) -> i64;

// ---------------------------------------------------------------- the program's state
// One App lives on the heap; the window keeps its address (GWLP_USERDATA), because
// the window procedure is called by Windows and koto has no global variables.
struct App {
    width: i32, height: i32,
    memdc: i64,          // memory DC holding the DIB section
    pixels: *u32,        // the DIB's pixels, 0x00RRGGBB, top-down rows
    frame: i32, paused: bool,
    cx: i32, cy: i32, click_frame: i32,   // ripple centre and start
    button: RECT,
    ps: PAINTSTRUCT,
    font: i64, small: i64,
    render_us: i32,      // last render time in microseconds
    text: [u8; 128],     // the status line
    wave: [i32; 1024],   // sine table, 0..255
}

// COLORREF for GDI is 0x00BBGGRR
inline fn rgb(r: u32, g: u32, b: u32) -> u32 { r | (g << 8) | (b << 16) }

// The plasma: four sine waves over x, y, x+y and the distance to the last click.
fn render(app: *App) {
    let w = app.width;
    let h = app.height;
    let t = app.frame;
    let s = &app.wave[0];                           // the table, indexed as a plain pointer
    let cx = app.cx;
    let cy = app.cy;
    let age = t - app.click_frame;
    let amp = max(256 - age * 2, 0);                // the ripple fades out over ~2 s
    for y in 0..h {
        let row = app.pixels + y * w;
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
            row[x] = ((r << 16) | (g << 8) | b) as u32;
        }
    }
}

fn text(hdc: i64, x: i32, y: i32, s: *u8) {
    TextOutA(hdc, x, y, s, strlen(s) as i32);
}

// GDI on top of the pixels, into the same memory DC
fn overlay(app: *App) {
    let dc = app.memdc;
    SetBkMode(dc, TRANSPARENT);
    let old_font = SelectObject(dc, app.font);
    SetTextColor(dc, rgb(0, 0, 0));
    text(dc, 22, 18, "koto + Win32 GDI");
    SetTextColor(dc, rgb(255, 255, 255));
    text(dc, 20, 16, "koto + Win32 GDI");

    SelectObject(dc, app.small);
    wsprintfA(&app.text[0], "frame %d    render %d.%03d ms    %d px", app.frame, app.render_us / 1000, app.render_us % 1000,
              app.width * app.height);
    SetTextColor(dc, rgb(255, 255, 255));
    text(dc, 22, 62, &app.text[0]);

    // the button
    let r = &app.button;
    let brush = CreateSolidBrush(if app.paused { rgb(200, 60, 60) } else { rgb(30, 30, 40) });
    let pen = CreatePen(0, 2, rgb(255, 255, 255));
    let old_brush = SelectObject(dc, brush);
    let old_pen = SelectObject(dc, pen);
    RoundRect(dc, r.left, r.top, r.right, r.bottom, 14, 14);
    text(dc, r.left + 18, r.top + 8, if app.paused { "RESUME" } else { "PAUSE" });

    // a ring around the last click, growing as the ripple spreads
    let age = app.frame - app.click_frame;
    if age < 120 {
        SelectObject(dc, GetStockObject(NULL_BRUSH));
        let rad = 8 + age * 2;
        Ellipse(dc, app.cx - rad, app.cy - rad, app.cx + rad, app.cy + rad);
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
    app.render_us = ((clock() - t0) * 1000000.0) as i32;
    overlay(app);
}

// ---------------------------------------------------------------- the window procedure
// Windows calls this (C calling convention) for every message to the window.
extern fn wndproc(hwnd: i64, msg: u32, wp: u64, lp: i64) -> i64 {
    if msg == WM_NCCREATE {
        // the last argument of CreateWindowExA (our App) arrives in CREATESTRUCTA
        let cs = lp as *CREATESTRUCTA;
        SetWindowLongPtrA(hwnd, GWLP_USERDATA, cs.lpCreateParams);
        return DefWindowProcA(hwnd, msg, wp, lp);
    }
    let app = GetWindowLongPtrA(hwnd, GWLP_USERDATA) as *App;
    if app as i64 == 0 {
        return DefWindowProcA(hwnd, msg, wp, lp);
    }
    if msg == WM_TIMER {
        if !app.paused {
            app.frame += 1;
            draw(app);
            InvalidateRect(hwnd, 0 as *RECT, 0);
        }
        return 0;
    }
    if msg == WM_PAINT {
        let hdc = BeginPaint(hwnd, &app.ps);
        BitBlt(hdc, 0, 0, app.width, app.height, app.memdc, 0, 0, SRCCOPY);
        EndPaint(hwnd, &app.ps);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1; // the whole client area is painted by WM_PAINT: no flicker
    }
    if msg == WM_LBUTTONDOWN {
        // x and y are signed 16-bit halves of lParam (GET_X_LPARAM / GET_Y_LPARAM)
        let p = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
        if PtInRect(&app.button, p) != 0 {          // POINT goes by value, in one register
            app.paused = !app.paused;
        } else {
            app.cx = p.x;
            app.cy = p.y;
            app.click_frame = app.frame;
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

    let app = alloc::<App>(1);                  // zero-filled
    app.width = w;
    app.height = h;
    app.cx = w * 2 / 3;
    app.cy = h / 2;
    app.click_frame = -1000;
    for i in 0..1024 {
        app.wave[i] = ((sin(i as f64 * 6.283185307179586 / 1024.0) + 1.0) * 127.5) as i32;
    }
    app.button = RECT { left: 20, top: h - 64, right: 140, bottom: h - 24 };
    app.font = CreateFontA(40, 0, 0, 0, FW_BOLD, 0, 0, 0, 0, 0, 0, ANTIALIASED_QUALITY, 0, "Segoe UI");
    app.small = CreateFontA(20, 0, 0, 0, FW_BOLD, 0, 0, 0, 0, 0, 0, ANTIALIASED_QUALITY, 0, "Consolas");

    // a 32-bit top-down DIB section: koto writes its pixels, GDI draws into it too
    let bmi = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>(), biWidth: w, biHeight: -h,   // negative height: rows top to bottom
        biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, biSizeImage: 0,
        biXPelsPerMeter: 0, biYPelsPerMeter: 0, biClrUsed: 0, biClrImportant: 0,
    };
    let mut bits = 0 as *u32;
    app.memdc = CreateCompatibleDC(0);
    let dib = CreateDIBSection(app.memdc, &bmi, DIB_RGB_COLORS, &bits, 0, 0);   // Windows writes `bits`
    if dib == 0 {
        return 1;
    }
    app.pixels = bits;
    let old_bitmap = SelectObject(app.memdc, dib);
    draw(app);

    let wc = WNDCLASSEXA {
        cbSize: size_of::<WNDCLASSEXA>(), style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: wndproc,                   // a koto function, called by Windows
        cbClsExtra: 0, cbWndExtra: 0, hInstance: inst, hIcon: 0,
        hCursor: LoadCursorA(0, IDC_ARROW), hbrBackground: 0,
        lpszMenuName: 0 as *u8, lpszClassName: "koto_window", hIconSm: 0,
    };
    if RegisterClassExA(&wc) == 0 {             // returns an ATOM (u16)
        return 2;
    }

    // window size for a w x h client area
    let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
    AdjustWindowRect(&r, WS_OVERLAPPEDWINDOW, 0);
    let hwnd = CreateWindowExA(0, "koto_window", "koto - Win32 window", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                               CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top,
                               0, 0, inst, app as i64);
    if hwnd == 0 {
        return 3;
    }
    SetTimer(hwnd, 1, 16, 0);

    let mut msg = MSG { hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: POINT { x: 0, y: 0 }, lPrivate: 0 };
    while GetMessageA(&msg, 0, 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }

    SelectObject(app.memdc, old_bitmap);
    DeleteObject(dib);
    DeleteDC(app.memdc);
    DeleteObject(app.font);
    DeleteObject(app.small);
    msg.wParam as i64   // the code given to PostQuitMessage
}
