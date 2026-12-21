// A triangle drawn with Direct3D 11. Resize the window: the triangle is redrawn to fit.
//
//   koto build examples\triangle.k --gui -o triangle.exe     (or run it under the JIT: koto examples\triangle.k)
//
// D3D11 objects are COM objects: a pointer to a struct whose first field points to a table
// of functions (the vtable). koto needs nothing special for that. An interface is a struct
// with one pointer, its vtable a struct of `fn(..)` pointers in the order of d3d11.h (the
// slots this program does not use are filled with `[i64; N]`), and a method call is
//   let f = obj.v.Method;  f(obj, ...);
// The shaders are HLSL, compiled when the program starts by d3dcompiler_47.dll, which is
// part of Windows. The exit code is 0, or the number of the step that failed (see `check`).

// ---------------------------------------------------------------- Win32
struct POINT { x: i32, y: i32 }
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
struct WNDCLASSEXA {
    cbSize: u32, style: u32,
    lpfnWndProc: fn(i64, u32, u64, i64) -> i64,
    cbClsExtra: i32, cbWndExtra: i32,
    hInstance: i64, hIcon: i64, hCursor: i64, hbrBackground: i64,
    lpszMenuName: *u8, lpszClassName: *u8, hIconSm: i64,
}
struct MSG { hwnd: i64, message: u32, wParam: u64, lParam: i64, time: u32, pt: POINT, lPrivate: u32 }

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const CW_USEDEFAULT: i32 = 0x8000_0000;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const IDC_ARROW: i64 = 32512;

extern "kernel32" fn GetModuleHandleA(name: *u8) -> i64;
extern "kernel32" fn LoadLibraryA(name: *u8) -> i64;
extern "kernel32" fn GetProcAddress(module: i64, name: *u8) -> i64;
extern "kernel32" fn OutputDebugStringA(s: *u8);
extern "kernel32" fn ExitProcess(code: u32);
extern "user32" fn RegisterClassExA(wc: *WNDCLASSEXA) -> u16;
extern "user32" fn AdjustWindowRect(r: *RECT, style: u32, menu: i32) -> i32;
extern "user32" fn CreateWindowExA(ex: u32, cls: *u8, title: *u8, style: u32, x: i32, y: i32, w: i32, h: i32,
                                   parent: i64, menu: i64, inst: i64, param: i64) -> i64;
extern "user32" fn GetMessageA(msg: *MSG, hwnd: i64, min: u32, max: u32) -> i32;
extern "user32" fn TranslateMessage(msg: *MSG) -> i32;
extern "user32" fn DispatchMessageA(msg: *MSG) -> i64;
extern "user32" fn DefWindowProcA(hwnd: i64, msg: u32, w: u64, l: i64) -> i64;
extern "user32" fn PostQuitMessage(code: i32);
extern "user32" fn LoadCursorA(inst: i64, name: i64) -> i64;
extern "user32" fn ValidateRect(hwnd: i64, r: *RECT) -> i32;
extern fn strlen(s: *u8) -> i64;

// ---------------------------------------------------------------- Direct3D 11 (C layout)
struct GUID { a: u32, b: u16, c: u16, d: [u8; 8] }
struct DXGI_RATIONAL { num: u32, den: u32 }
struct DXGI_MODE_DESC { Width: u32, Height: u32, RefreshRate: DXGI_RATIONAL, Format: u32, ScanlineOrdering: u32, Scaling: u32 }
struct DXGI_SAMPLE_DESC { Count: u32, Quality: u32 }
struct DXGI_SWAP_CHAIN_DESC {
    BufferDesc: DXGI_MODE_DESC, SampleDesc: DXGI_SAMPLE_DESC, BufferUsage: u32, BufferCount: u32,
    OutputWindow: i64, Windowed: i32, SwapEffect: u32, Flags: u32,
}
struct D3D11_BUFFER_DESC { ByteWidth: u32, Usage: u32, BindFlags: u32, CPUAccessFlags: u32, MiscFlags: u32, StructureByteStride: u32 }
struct D3D11_SUBRESOURCE_DATA { pSysMem: *Vertex, SysMemPitch: u32, SysMemSlicePitch: u32 }
struct D3D11_INPUT_ELEMENT_DESC {
    SemanticName: *u8, SemanticIndex: u32, Format: u32, InputSlot: u32, AlignedByteOffset: u32,
    InputSlotClass: u32, InstanceDataStepRate: u32,
}
struct D3D11_VIEWPORT { TopLeftX: f32, TopLeftY: f32, Width: f32, Height: f32, MinDepth: f32, MaxDepth: f32 }

const DXGI_FORMAT_R32G32B32_FLOAT: u32 = 6;
const DXGI_FORMAT_R32G32_FLOAT: u32 = 16;
const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 0x20;
const DXGI_SWAP_EFFECT_FLIP_DISCARD: u32 = 4;
const D3D_DRIVER_TYPE_HARDWARE: u32 = 1;
const D3D_DRIVER_TYPE_WARP: u32 = 5;
const D3D11_SDK_VERSION: u32 = 7;
const D3D11_USAGE_IMMUTABLE: u32 = 1;
const D3D11_BIND_VERTEX_BUFFER: u32 = 1;
const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;

// Interfaces. The number before each method is its slot. Objects whose methods are never
// called, except Release, are all `Unknown`. HRESULT is an i32: negative means failure.
struct UnknownVtbl { QueryInterface: i64, AddRef: i64, Release: fn(*Unknown) -> u32 }
struct Unknown { v: *UnknownVtbl }

struct BlobVtbl { _0: [i64; 3], GetBufferPointer: fn(*Blob) -> *u8, GetBufferSize: fn(*Blob) -> u64 }
struct Blob { v: *BlobVtbl }

struct SwapChainVtbl {
    _0: [i64; 8],
    Present: fn(*SwapChain, u32, u32) -> i32,                                       // 8
    GetBuffer: fn(*SwapChain, u32, *GUID, **Unknown) -> i32,                        // 9
    _10: [i64; 3],
    ResizeBuffers: fn(*SwapChain, u32, u32, u32, u32, u32) -> i32,                  // 13
}
struct SwapChain { v: *SwapChainVtbl }

struct DeviceVtbl {
    _0: [i64; 3],
    CreateBuffer: fn(*Device, *D3D11_BUFFER_DESC, *D3D11_SUBRESOURCE_DATA, **Unknown) -> i32,   // 3
    _4: [i64; 5],
    CreateRenderTargetView: fn(*Device, *Unknown, i64, **Unknown) -> i32,           // 9
    _10: i64,
    CreateInputLayout: fn(*Device, *D3D11_INPUT_ELEMENT_DESC, u32, *u8, u64, **Unknown) -> i32, // 11
    CreateVertexShader: fn(*Device, *u8, u64, i64, **Unknown) -> i32,               // 12
    _13: [i64; 2],
    CreatePixelShader: fn(*Device, *u8, u64, i64, **Unknown) -> i32,                // 15
}
struct Device { v: *DeviceVtbl }

struct ContextVtbl {
    _0: [i64; 9],
    PSSetShader: fn(*Context, *Unknown, i64, u32),                                  // 9
    _10: i64,
    VSSetShader: fn(*Context, *Unknown, i64, u32),                                  // 11
    _12: i64,
    Draw: fn(*Context, u32, u32),                                                   // 13
    _14: [i64; 3],
    IASetInputLayout: fn(*Context, *Unknown),                                       // 17
    IASetVertexBuffers: fn(*Context, u32, u32, **Unknown, *u32, *u32),              // 18
    _19: [i64; 5],
    IASetPrimitiveTopology: fn(*Context, u32),                                      // 24
    _25: [i64; 8],
    OMSetRenderTargets: fn(*Context, u32, **Unknown, i64),                          // 33
    _34: [i64; 10],
    RSSetViewports: fn(*Context, u32, *D3D11_VIEWPORT),                             // 44
    _45: [i64; 5],
    ClearRenderTargetView: fn(*Context, *Unknown, *f32),                            // 50
}
struct Context { v: *ContextVtbl }

extern "d3d11" fn D3D11CreateDeviceAndSwapChain(
    adapter: i64, driver: u32, software: i64, flags: u32, levels: *u32, nlevels: u32, sdk: u32,
    desc: *DXGI_SWAP_CHAIN_DESC, swap: **SwapChain, device: **Device, level: *u32, context: **Context) -> i32;

// ---------------------------------------------------------------- constant data
struct Vertex { x: f32, y: f32, r: f32, g: f32, b: f32 }

static vertices: [Vertex; 3] = [                    // clockwise: the front face
    Vertex { x: 0.0, y: 0.7, r: 1.0, g: 0.2, b: 0.2 },
    Vertex { x: 0.7, y: -0.6, r: 0.2, g: 1.0, b: 0.3 },
    Vertex { x: -0.7, y: -0.6, r: 0.2, g: 0.4, b: 1.0 },
];
static layout_desc: [D3D11_INPUT_ELEMENT_DESC; 2] = [
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "POSITION", Format: DXGI_FORMAT_R32G32_FLOAT, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "COLOR", Format: DXGI_FORMAT_R32G32B32_FLOAT, AlignedByteOffset: 8, .. },
];
static background: [f32; 4] = [0.07, 0.08, 0.12, 1.0];
static IID_ID3D11Texture2D: GUID = GUID { a: 0x6f15aaf2, b: 0xd208, c: 0x4e89, d: [0x9a, 0xb4, 0x48, 0x95, 0x35, 0xd3, 0x4f, 0x9c] };

// ---------------------------------------------------------------- state
static mut swap: *SwapChain;
static mut device: *Device;
static mut context: *Context;
static mut target: *Unknown;                        // the view of the back buffer that is drawn to
static mut layout: *Unknown;
static mut vertex_shader: *Unknown;
static mut pixel_shader: *Unknown;
static mut vertex_buffer: *Unknown;
static mut width: i32 = 720;
static mut height: i32 = 480;

// stop with exit code `step` if a D3D call failed
fn check(hr: i32, step: u32) {
    if hr < 0 { ExitProcess(step); }
}

fn release(p: *Unknown) {
    if p as i64 != 0 {
        let f = p.v.Release;
        f(p);
    }
}

fn compile(source: *u8, model: *u8, step: u32) -> *Blob {
    // looked up by hand: the DLL is d3dcompiler_47.dll but its import library is d3dcompiler.lib
    let D3DCompile = GetProcAddress(LoadLibraryA("d3dcompiler_47.dll"), "D3DCompile")
        as fn(*u8, u64, *u8, i64, i64, *u8, *u8, u32, u32, **Blob, **Blob) -> i32;
    if D3DCompile as i64 == 0 { ExitProcess(step); }
    let mut code = 0 as *Blob;
    let mut errors = 0 as *Blob;
    let hr = D3DCompile(source, strlen(source) as u64, 0 as *u8, 0, 0, "main", model, 0, 0, &code, &errors);
    if errors as i64 != 0 {
        let text = errors.v.GetBufferPointer;
        OutputDebugStringA(text(errors));
        release(errors as *Unknown);
    }
    check(hr, step);
    code
}

// the view of the swap chain's back buffer; made again whenever the buffers change size
fn create_target() {
    let mut buffer = 0 as *Unknown;
    let get_buffer = swap.v.GetBuffer;
    check(get_buffer(swap, 0, &IID_ID3D11Texture2D, &buffer), 20);
    let create_view = device.v.CreateRenderTargetView;
    check(create_view(device, buffer, 0, &target), 21);
    release(buffer);
}

fn init(hwnd: i64) {
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, .. },      // size 0: the window's
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, .. },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, OutputWindow: hwnd,
        Windowed: 1, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, ..
    };
    let mut hr = D3D11CreateDeviceAndSwapChain(0, D3D_DRIVER_TYPE_HARDWARE, 0, 0, 0 as *u32, 0, D3D11_SDK_VERSION,
                                               &desc, &swap, &device, 0 as *u32, &context);
    if hr < 0 {                                     // no usable GPU: Windows' software renderer
        hr = D3D11CreateDeviceAndSwapChain(0, D3D_DRIVER_TYPE_WARP, 0, 0, 0 as *u32, 0, D3D11_SDK_VERSION,
                                           &desc, &swap, &device, 0 as *u32, &context);
    }
    check(hr, 10);
    create_target();

    let vs = compile("struct V { float4 pos : SV_Position; float3 color : COLOR; }; V main(float2 p : POSITION, float3 c : COLOR) { V v; v.pos = float4(p, 0, 1); v.color = c; return v; }", "vs_4_0", 11);
    let ps = compile("float4 main(float4 pos : SV_Position, float3 color : COLOR) : SV_Target { return float4(color, 1); }", "ps_4_0", 12);
    let ptr = vs.v.GetBufferPointer;                // both blobs share one vtable type
    let size = vs.v.GetBufferSize;
    let create_vs = device.v.CreateVertexShader;
    check(create_vs(device, ptr(vs), size(vs), 0, &vertex_shader), 13);
    let create_ps = device.v.CreatePixelShader;
    check(create_ps(device, ptr(ps), size(ps), 0, &pixel_shader), 14);
    let create_layout = device.v.CreateInputLayout;
    check(create_layout(device, &layout_desc[0], 2, ptr(vs), size(vs), &layout), 15);
    release(vs as *Unknown);
    release(ps as *Unknown);

    let bd = D3D11_BUFFER_DESC { ByteWidth: size_of::<[Vertex; 3]>(), Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_VERTEX_BUFFER, .. };
    let data = D3D11_SUBRESOURCE_DATA { pSysMem: &vertices[0], .. };
    let create_buffer = device.v.CreateBuffer;
    check(create_buffer(device, &bd, &data, &vertex_buffer), 16);
}

fn draw() {
    let c = context;
    let vt = c.v;
    let viewport = D3D11_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, .. };
    let set_viewports = vt.RSSetViewports;
    set_viewports(c, 1, &viewport);
    let set_targets = vt.OMSetRenderTargets;        // every frame: Present unbinds a flip-model buffer
    set_targets(c, 1, &target, 0);
    let clear = vt.ClearRenderTargetView;
    clear(c, target, &background[0]);

    let stride: u32 = size_of::<Vertex>();
    let offset: u32 = 0;
    let set_buffers = vt.IASetVertexBuffers;
    set_buffers(c, 0, 1, &vertex_buffer, &stride, &offset);
    let set_layout = vt.IASetInputLayout;
    set_layout(c, layout);
    let set_topology = vt.IASetPrimitiveTopology;
    set_topology(c, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    let set_vs = vt.VSSetShader;
    set_vs(c, vertex_shader, 0, 0);
    let set_ps = vt.PSSetShader;
    set_ps(c, pixel_shader, 0, 0);
    let draw_vertices = vt.Draw;
    draw_vertices(c, 3, 0);

    let present = swap.v.Present;
    check(present(swap, 1, 0), 30);
}

fn resize(w: i32, h: i32) {
    width = w;
    height = h;
    let set_targets = context.v.OMSetRenderTargets; // nothing may refer to the old buffers
    set_targets(context, 0, 0 as **Unknown, 0);
    release(target);
    target = 0 as *Unknown;
    let resize_buffers = swap.v.ResizeBuffers;
    check(resize_buffers(swap, 0, w as u32, h as u32, 0, 0), 22);
    create_target();
}

extern fn wndproc(hwnd: i64, msg: u32, wp: u64, lp: i64) -> i64 {
    if msg == WM_SIZE {
        let w = lp as u16 as i32;
        let h = (lp >> 16) as u16 as i32;
        // the first WM_SIZE comes before the swap chain exists; minimized windows are 0 x 0
        if swap as i64 != 0 && w > 0 && h > 0 {
            resize(w, h);
            draw();
        }
        return 0;
    }
    if msg == WM_PAINT {
        ValidateRect(hwnd, 0 as *RECT);
        if swap as i64 != 0 { draw(); }
        return 0;
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcA(hwnd, msg, wp, lp)
}

fn main() -> i64 {
    let inst = GetModuleHandleA(0 as *u8);
    let wc = WNDCLASSEXA {
        cbSize: size_of::<WNDCLASSEXA>(), lpfnWndProc: wndproc, hInstance: inst,
        hCursor: LoadCursorA(0, IDC_ARROW), lpszClassName: "koto_triangle", ..
    };
    if RegisterClassExA(&wc) == 0 { return 1; }
    let r = RECT { right: width, bottom: height, .. };
    AdjustWindowRect(&r, WS_OVERLAPPEDWINDOW, 0);
    let hwnd = CreateWindowExA(0, "koto_triangle", "koto - Direct3D 11 triangle", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                               CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, 0, 0, inst, 0);
    if hwnd == 0 { return 2; }
    init(hwnd);
    draw();

    let mut msg = MSG { .. };
    while GetMessageA(&msg, 0, 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }

    release(vertex_buffer);
    release(layout);
    release(pixel_shader);
    release(vertex_shader);
    release(target);
    release(swap as *Unknown);
    release(context as *Unknown);
    release(device as *Unknown);
    msg.wParam as i64
}
