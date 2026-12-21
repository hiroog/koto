// A triangle drawn with Direct3D 11. Resize the window: the triangle is redrawn to fit.
//
//   koto build examples\triangle.k --gui -o triangle.exe     (or run it under the JIT: koto examples\triangle.k)
//
// D3D11 objects are COM objects: a pointer to a struct whose first field points to a table
// of functions (the vtable). koto needs nothing special for that. An interface is a struct
// with one pointer, its vtable a struct of `fn(..)` pointers, and a method call is, as in C,
//   obj.lpVtbl.Method(obj, ...)
// The declarations of Windows are in triangle_win32.k: `koto bind examples\triangle.k` takes
// what this program uses from the headers named below.
// The shaders are HLSL, compiled when the program starts by d3dcompiler_47.dll, which is
// part of Windows. The exit code is 0, or the number of the step that failed (see `check`).

use "triangle_win32.k" from "windows.h", "d3d11.h", "string.h";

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
static vertex_hlsl: *u8 = """
    struct V {
        float4 pos : SV_Position;
        float3 color : COLOR;
    };

    V main(float2 p : POSITION, float3 c : COLOR) {
        V v;
        v.pos = float4(p, 0, 1);
        v.color = c;
        return v;
    }
    """;
static pixel_hlsl: *u8 = """
    float4 main(float4 pos : SV_Position, float3 color : COLOR) : SV_Target {
        return float4(color, 1);
    }
    """;
static background: [f32; 4] = [0.07, 0.08, 0.12, 1.0];

// ---------------------------------------------------------------- state
static mut swap: *IDXGISwapChain;
static mut device: *ID3D11Device;
static mut context: *ID3D11DeviceContext;
static mut target: *ID3D11RenderTargetView;         // the view of the back buffer that is drawn to
static mut layout: *ID3D11InputLayout;
static mut vertex_shader: *ID3D11VertexShader;
static mut pixel_shader: *ID3D11PixelShader;
static mut vertex_buffer: *ID3D11Buffer;
static mut width: i32 = 720;
static mut height: i32 = 480;

// stop with exit code `step` if a D3D call failed
fn check(hr: i32, step: u32) {
    if hr < 0 { ExitProcess(step); }
}

fn release(object: *void) {                         // any COM object starts like an IUnknown
    let p = object as *IUnknown;
    if p != null { p.lpVtbl.Release(p); }
}

fn compile(source: *u8, model: *u8, step: u32) -> *ID3DBlob {
    // looked up by hand: the DLL is d3dcompiler_47.dll but its import library is d3dcompiler.lib
    let D3DCompile = GetProcAddress(LoadLibraryA("d3dcompiler_47.dll"), "D3DCompile")
        as fn(*u8, u64, *u8, *void, *IUnknown, *u8, *u8, u32, u32, **ID3DBlob, **ID3DBlob) -> i32;
    if D3DCompile == null { ExitProcess(step); }
    let mut code: *ID3DBlob = null;
    let mut errors: *ID3DBlob = null;
    let hr = D3DCompile(source, strlen(source), null, null, null, "main", model, 0, 0, &code, &errors);
    if errors != null {
        OutputDebugStringA(errors.lpVtbl.GetBufferPointer(errors) as *u8);
        release(errors);
    }
    check(hr, step);
    code
}

// the view of the swap chain's back buffer; made again whenever the buffers change size
fn create_target() {
    let mut buffer: *ID3D11Texture2D = null;
    check(swap.lpVtbl.GetBuffer(swap, 0, &IID_ID3D11Texture2D, &buffer as **void), 20);
    check(device.lpVtbl.CreateRenderTargetView(device, buffer as *ID3D11Resource, null, &target), 21);
    release(buffer);
}

fn init(hwnd: HWND) {
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, .. },      // size 0: the window's
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, .. },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, OutputWindow: hwnd,
        Windowed: 1, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, ..
    };
    let mut hr = D3D11CreateDeviceAndSwapChain(null, D3D_DRIVER_TYPE_HARDWARE, null, 0, null, 0, D3D11_SDK_VERSION,
                                               &desc, &swap, &device, null, &context);
    if hr < 0 {                                     // no usable GPU: Windows' software renderer
        hr = D3D11CreateDeviceAndSwapChain(null, D3D_DRIVER_TYPE_WARP, null, 0, null, 0, D3D11_SDK_VERSION,
                                           &desc, &swap, &device, null, &context);
    }
    check(hr, 10);
    create_target();

    let vs = compile(vertex_hlsl, "vs_4_0", 11);
    let ps = compile(pixel_hlsl, "ps_4_0", 12);
    check(device.lpVtbl.CreateVertexShader(device, vs.lpVtbl.GetBufferPointer(vs), vs.lpVtbl.GetBufferSize(vs), null, &vertex_shader), 13);
    check(device.lpVtbl.CreatePixelShader(device, ps.lpVtbl.GetBufferPointer(ps), ps.lpVtbl.GetBufferSize(ps), null, &pixel_shader), 14);
    check(device.lpVtbl.CreateInputLayout(device, &layout_desc[0], 2, vs.lpVtbl.GetBufferPointer(vs), vs.lpVtbl.GetBufferSize(vs), &layout), 15);
    release(vs);
    release(ps);

    let bd = D3D11_BUFFER_DESC { ByteWidth: size_of::<[Vertex; 3]>(), Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_VERTEX_BUFFER, .. };
    let data = D3D11_SUBRESOURCE_DATA { pSysMem: &vertices[0], .. };
    check(device.lpVtbl.CreateBuffer(device, &bd, &data, &vertex_buffer), 16);
}

fn draw() {
    let c = context;
    let viewport = D3D11_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, .. };
    c.lpVtbl.RSSetViewports(c, 1, &viewport);
    // every frame: Present unbinds a flip-model buffer
    c.lpVtbl.OMSetRenderTargets(c, 1, &target, null);
    c.lpVtbl.ClearRenderTargetView(c, target, &background[0]);

    let stride: u32 = size_of::<Vertex>();
    let offset: u32 = 0;
    c.lpVtbl.IASetVertexBuffers(c, 0, 1, &vertex_buffer, &stride, &offset);
    c.lpVtbl.IASetInputLayout(c, layout);
    c.lpVtbl.IASetPrimitiveTopology(c, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c.lpVtbl.VSSetShader(c, vertex_shader, null, 0);
    c.lpVtbl.PSSetShader(c, pixel_shader, null, 0);
    c.lpVtbl.Draw(c, 3, 0);

    check(swap.lpVtbl.Present(swap, 1, 0), 30);
}

fn resize(w: i32, h: i32) {
    width = w;
    height = h;
    // nothing may refer to the old buffers
    context.lpVtbl.OMSetRenderTargets(context, 0, null, null);
    release(target);
    target = null;
    check(swap.lpVtbl.ResizeBuffers(swap, 0, w as u32, h as u32, 0, 0), 22);
    create_target();
}

extern fn wndproc(hwnd: HWND, msg: u32, wp: u64, lp: i64) -> i64 {
    match msg {
        WM_SIZE => {
            let w = lp as u16 as i32;
            let h = (lp >> 16) as u16 as i32;
            // the first WM_SIZE comes before the swap chain exists; minimized windows are 0 x 0
            if swap != null && w > 0 && h > 0 {
                resize(w, h);
                draw();
            }
            0
        }
        WM_PAINT => {
            ValidateRect(hwnd, null);
            if swap != null { draw(); }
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
    let inst = GetModuleHandleA(null);
    let wc = WNDCLASSEXA {
        cbSize: size_of::<WNDCLASSEXA>(), lpfnWndProc: wndproc, hInstance: inst,
        hCursor: LoadCursorA(null, IDC_ARROW as *u8), lpszClassName: "koto_triangle", ..
    };
    if RegisterClassExA(&wc) == 0 { return 1; }
    let r = RECT { right: width, bottom: height, .. };
    AdjustWindowRect(&r, WS_OVERLAPPEDWINDOW, 0);
    let hwnd = CreateWindowExA(0, "koto_triangle", "koto - Direct3D 11 triangle", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                               CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, null, null, inst, null);
    if hwnd == null { return 2; }
    init(hwnd);
    draw();

    let mut msg = MSG { .. };
    while GetMessageA(&msg, null, 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }

    release(vertex_buffer);
    release(layout);
    release(pixel_shader);
    release(vertex_shader);
    release(target);
    release(swap);
    release(context);
    release(device);
    msg.wParam as i64
}
