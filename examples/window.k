// A Win32 window drawn by koto: an animated plasma computed pixel by pixel in koto,
// written straight into a GDI DIB section, with GDI text and shapes on top.
// Click: a ripple starts there. Click the button: pause / resume. Close the window to exit.
//
//   koto build examples\window.k --gui -o window.exe     (or run it under the JIT: koto examples\window.k)
//
// The declarations of Windows are in window_win32.k: `koto bind examples\window.k` takes what
// this program uses from the headers named below.
// Uses: Win32 structs with the layout of C (u16 / u32 fields, fixed-size arrays),
// passed by address (`&wc`, `&app.ps`) and by value (POINT for PtInRect), a koto function
// as the window procedure (`extern fn` with a body, stored in WNDCLASSEXA as a `fn(..)`
// pointer), a global variable for the state (`static mut app`), struct literals that
// leave the zero fields out (`WNDCLASSEXA { cbSize: .., .. }`), constants and hex literals.

use "window_win32.k" from "windows.h", "math.h", "string.h";

extern "user32" fn wsprintfA(buf: *u8, fmt: *u8, a: i32, b: i32, c: i32, d: i32) -> i32; // C varargs: ints only

// ---------------------------------------------------------------- the program's state
// One global App: the window procedure is called by Windows, so it cannot be passed one.
struct App {
    width: i32, height: i32,
    memdc: HDC,          // memory DC holding the DIB section
    pixels: *u32,        // the DIB's pixels, 0x00RRGGBB, top-down rows
    frame: i32, paused: bool,
    cx: i32, cy: i32, click_frame: i32,   // ripple centre and start
    button: RECT,
    ps: PAINTSTRUCT,
    font: HFONT, small: HFONT,
    render_us: i32,      // last render time in microseconds
    text: [u8; 128],     // the status line
    wave: [i32; 1024],   // sine table, 0..255
}
static mut app: App;     // all zero until main fills it in

// COLORREF for GDI is 0x00BBGGRR
inline fn rgb(r: u32, g: u32, b: u32) -> u32 { r | (g << 8) | (b << 16) }

// The plasma: four sine waves over x, y, x+y and the distance to the last click.
fn render() {
    let w = app.width;
    let h = app.height;
    let t = app.frame;
    let s = app.wave[..];                           // the table, as a slice
    let cx = app.cx;
    let cy = app.cy;
    let age = t - app.click_frame;
    let amp = max(256 - age * 2, 0);                // the ripple fades out over ~2 s
    for y in 0..h {
        let row = (app.pixels + y * w)[0..w];
        let sy = s[(y * 3 + t * 2) & 1023] + s[(y * 2 - t * 3) & 1023];
        let dy = y - cy;
        for mut pixel in row, x in 0i32.. {
            let dx = x - cx;
            let d = (sqrt((dx * dx + dy * dy) as f32) * 12.0) as i32;   // distance, in table steps (12 per pixel)
            let ripple = (s[(d - age * 24) & 1023] - 128) * amp / 256 * 2;
            let v = sy + s[(x * 2 + t) & 1023] + s[(x + y + t * 4) & 1023] + ripple;
            let r = s[(v + t * 2) & 1023];
            let g = s[(v * 2 + 340) & 1023] * 3 / 4;
            let b = s[(v + 680 - t) & 1023];
            pixel = ((r << 16) | (g << 8) | b) as u32;
        }
    }
}

fn text(hdc: HDC, x: i32, y: i32, s: *u8) {
    TextOutA(hdc, x, y, s, strlen(s) as i32);
}

// GDI on top of the pixels, into the same memory DC
fn overlay() {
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

fn draw() {
    let t0 = clock();
    render();
    app.render_us = ((clock() - t0) * 1000000.0) as i32;
    overlay();
}

// ---------------------------------------------------------------- the window procedure
// Windows calls this (C calling convention) for every message to the window.
extern fn wndproc(hwnd: HWND, msg: u32, wp: u64, lp: i64) -> i64 {
    match msg {
        WM_TIMER => {
            if !app.paused {
                app.frame += 1;
                draw();
                InvalidateRect(hwnd, null, 0);
            }
            0
        }
        WM_PAINT => {
            let hdc = BeginPaint(hwnd, &app.ps);
            BitBlt(hdc, 0, 0, app.width, app.height, app.memdc, 0, 0, SRCCOPY);
            EndPaint(hwnd, &app.ps);
            0
        }
        WM_ERASEBKGND => 1,                         // the whole client area is painted by WM_PAINT: no flicker
        WM_LBUTTONDOWN => {
            // x and y are signed 16-bit halves of lParam (GET_X_LPARAM / GET_Y_LPARAM)
            let p = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
            if PtInRect(&app.button, p) != 0 {          // POINT goes by value, in one register
                app.paused = !app.paused;
            } else {
                app.cx = p.x;
                app.cy = p.y;
                app.click_frame = app.frame;
            }
            draw();
            InvalidateRect(hwnd, null, 0);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, 1);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcA(hwnd, msg, wp, lp),
    }
}

fn main() -> i64 {
    let w: i32 = 720;
    let h: i32 = 405;
    let inst = GetModuleHandleA(null);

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
        biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..             // the rest is zero
    };
    app.memdc = CreateCompatibleDC(null);
    let dib = CreateDIBSection(app.memdc, &bmi as *BITMAPINFO, DIB_RGB_COLORS, &app.pixels as **void, null, 0);   // Windows writes `app.pixels`
    if dib == null {
        return 1;
    }
    let old_bitmap = SelectObject(app.memdc, dib);
    draw();

    let wc = WNDCLASSEXA {
        cbSize: size_of::<WNDCLASSEXA>(), style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: wndproc,                   // a koto function, called by Windows
        hInstance: inst, hCursor: LoadCursorA(null, IDC_ARROW as *u8), lpszClassName: "koto_window", ..
    };
    if RegisterClassExA(&wc) == 0 {             // returns an ATOM (u16)
        return 2;
    }

    // window size for a w x h client area
    let mut r = RECT { right: w, bottom: h, .. };
    AdjustWindowRect(&r, WS_OVERLAPPEDWINDOW, 0);
    let hwnd = CreateWindowExA(0, "koto_window", "koto - Win32 window", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                               CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top,
                               null, null, inst, null);
    if hwnd == null {
        return 3;
    }
    SetTimer(hwnd, 1, 16, null);

    let mut msg = MSG { .. };
    while GetMessageA(&msg, null, 0, 0) > 0 {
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
