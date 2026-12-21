// Written by `koto bind window.k` from windows.h, math.h, string.h (Windows SDK 10.0.26100.0).
// Do not edit: change window.k and run it again.

type HBITMAP = *HBITMAP__;
type HBRUSH = *HBRUSH__;
type HCURSOR = *HICON__;
type HDC = *HDC__;
type HFONT = *HFONT__;
type HICON = *HICON__;
type HINSTANCE = *HINSTANCE__;
type HMENU = *HMENU__;
type HMODULE = *HINSTANCE__;
type HPEN = *HPEN__;
type HWND = *HWND__;

struct HBITMAP__;
struct HBRUSH__;
struct HDC__;
struct HFONT__;
struct HICON__;
struct HINSTANCE__;
struct HMENU__;
struct HPEN__;
struct HWND__;

struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
struct PAINTSTRUCT { hdc: HDC, fErase: i32, rcPaint: RECT, fRestore: i32, fIncUpdate: i32, rgbReserved: [u8; 32] }
struct POINT { x: i32, y: i32 }
struct BITMAPINFOHEADER {
    biSize: u32,
    biWidth: i32,
    biHeight: i32,
    biPlanes: u16,
    biBitCount: u16,
    biCompression: u32,
    biSizeImage: u32,
    biXPelsPerMeter: i32,
    biYPelsPerMeter: i32,
    biClrUsed: u32,
    biClrImportant: u32,
}
struct RGBQUAD { rgbBlue: u8, rgbGreen: u8, rgbRed: u8, rgbReserved: u8 }
struct BITMAPINFO { bmiHeader: BITMAPINFOHEADER, bmiColors: [RGBQUAD; 1] }
struct WNDCLASSEXA {
    cbSize: u32,
    style: u32,
    lpfnWndProc: fn(HWND, u32, u64, i64) -> i64,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HINSTANCE,
    hIcon: HICON,
    hCursor: HCURSOR,
    hbrBackground: HBRUSH,
    lpszMenuName: *u8,
    lpszClassName: *u8,
    hIconSm: HICON,
}
struct MSG { hwnd: HWND, message: u32, wParam: u64, lParam: i64, time: u32, pt: POINT }

const ANTIALIASED_QUALITY = 4;
const BI_RGB = 0;
const CS_HREDRAW = 2;
const CS_VREDRAW = 1;
const CW_USEDEFAULT = -2147483648; // 0x80000000
const DIB_RGB_COLORS = 0;
const FW_BOLD = 700;
const IDC_ARROW = 0x7F00;
const NULL_BRUSH = 5;
const SRCCOPY = 0xCC0020;
const TRANSPARENT = 1;
const WM_DESTROY = 2;
const WM_ERASEBKGND = 20;
const WM_LBUTTONDOWN = 0x201;
const WM_PAINT = 15;
const WM_TIMER = 0x113;
const WS_OVERLAPPEDWINDOW = 0xCF0000;
const WS_VISIBLE = 0x10000000;

extern fn sin(_X: f64) -> f64;
extern fn strlen(_Str: *u8) -> u64;
extern "gdi32" fn BitBlt(hdc: HDC, x: i32, y: i32, cx: i32, cy: i32, hdcSrc: HDC, x1: i32, y1: i32, rop: u32) -> i32;
extern "gdi32" fn CreateCompatibleDC(hdc: HDC) -> HDC;
extern "gdi32" fn CreateDIBSection(hdc: HDC, pbmi: *BITMAPINFO, usage: u32, ppvBits: **void, hSection: *void, offset: u32) -> HBITMAP;
extern "gdi32" fn CreateFontA(cHeight: i32, cWidth: i32, cEscapement: i32, cOrientation: i32, cWeight: i32, bItalic: u32, bUnderline: u32, bStrikeOut: u32, iCharSet: u32, iOutPrecision: u32, iClipPrecision: u32, iQuality: u32, iPitchAndFamily: u32, pszFaceName: *u8) -> HFONT;
extern "gdi32" fn CreatePen(iStyle: i32, cWidth: i32, color: u32) -> HPEN;
extern "gdi32" fn CreateSolidBrush(color: u32) -> HBRUSH;
extern "gdi32" fn DeleteDC(hdc: HDC) -> i32;
extern "gdi32" fn DeleteObject(ho: *void) -> i32;
extern "gdi32" fn Ellipse(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32) -> i32;
extern "gdi32" fn GetStockObject(i: i32) -> *void;
extern "gdi32" fn RoundRect(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> i32;
extern "gdi32" fn SelectObject(hdc: HDC, h: *void) -> *void;
extern "gdi32" fn SetBkMode(hdc: HDC, mode: i32) -> i32;
extern "gdi32" fn SetTextColor(hdc: HDC, color: u32) -> u32;
extern "gdi32" fn TextOutA(hdc: HDC, x: i32, y: i32, lpString: *u8, c: i32) -> i32;
extern "kernel32" fn GetModuleHandleA(lpModuleName: *u8) -> HMODULE;
extern "user32" fn AdjustWindowRect(lpRect: *RECT, dwStyle: u32, bMenu: i32) -> i32;
extern "user32" fn BeginPaint(hWnd: HWND, lpPaint: *PAINTSTRUCT) -> HDC;
extern "user32" fn CreateWindowExA(dwExStyle: u32, lpClassName: *u8, lpWindowName: *u8, dwStyle: u32, X: i32, Y: i32, nWidth: i32, nHeight: i32, hWndParent: HWND, hMenu: HMENU, hInstance: HINSTANCE, lpParam: *void) -> HWND;
extern "user32" fn DefWindowProcA(hWnd: HWND, Msg: u32, wParam: u64, lParam: i64) -> i64;
extern "user32" fn DispatchMessageA(lpMsg: *MSG) -> i64;
extern "user32" fn EndPaint(hWnd: HWND, lpPaint: *PAINTSTRUCT) -> i32;
extern "user32" fn GetMessageA(lpMsg: *MSG, hWnd: HWND, wMsgFilterMin: u32, wMsgFilterMax: u32) -> i32;
extern "user32" fn InvalidateRect(hWnd: HWND, lpRect: *RECT, bErase: i32) -> i32;
extern "user32" fn KillTimer(hWnd: HWND, uIDEvent: u64) -> i32;
extern "user32" fn LoadCursorA(hInstance: HINSTANCE, lpCursorName: *u8) -> HCURSOR;
extern "user32" fn PostQuitMessage(nExitCode: i32);
extern "user32" fn PtInRect(lprc: *RECT, pt: POINT) -> i32;
extern "user32" fn RegisterClassExA(_0: *WNDCLASSEXA) -> u16;
extern "user32" fn SetTimer(hWnd: HWND, nIDEvent: u64, uElapse: u32, lpTimerFunc: fn(HWND, u32, u64, u32)) -> u64;
extern "user32" fn TranslateMessage(lpMsg: *MSG) -> i32;
