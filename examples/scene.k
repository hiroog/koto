// A small 3D scene with Direct3D 11: turning cubes with a depth buffer, a camera, and
// 8192 particles that koto updates every frame (SoA arrays, 8 lanes at a time).
//
//   koto build examples\scene.k --gui -o scene.exe     (or run it under the JIT: koto examples\scene.k)
//
// W A S D move, Q E down and up, Shift faster, arrow keys or left-button drag look around,
// wheel moves forward and back, V turns vsync on and off, R resets the camera, Esc quits.
// The title bar shows the average frame time over the last half second.
//
// How COM objects are declared and called is explained in triangle.k. The exit code is 0,
// or the number of the step that failed (see `check`).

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
const WM_KILLFOCUS: u32 = 0x0008;
const WM_QUIT: u32 = 0x0012;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const PM_REMOVE: u32 = 1;
const IDC_ARROW: i64 = 32512;
const VK_SHIFT: i32 = 0x10;
const VK_ESCAPE: u64 = 0x1B;
const VK_LEFT: i32 = 0x25;
const VK_UP: i32 = 0x26;
const VK_RIGHT: i32 = 0x27;
const VK_DOWN: i32 = 0x28;
const KEYS: i32 = 256;                              // virtual key codes
const KEY_A: i32 = 0x41;                            // letter keys are the ASCII capitals
const KEY_D: i32 = 0x44;
const KEY_E: i32 = 0x45;
const KEY_Q: i32 = 0x51;
const KEY_R: u64 = 0x52;
const KEY_S: i32 = 0x53;
const KEY_V: u64 = 0x56;
const KEY_W: i32 = 0x57;

extern "kernel32" fn GetModuleHandleA(name: *u8) -> i64;
extern "kernel32" fn LoadLibraryA(name: *u8) -> i64;
extern "kernel32" fn GetProcAddress(module: i64, name: *u8) -> i64;
extern "kernel32" fn OutputDebugStringA(s: *u8);
extern "kernel32" fn ExitProcess(code: u32);
extern "kernel32" fn Sleep(ms: u32);
extern "user32" fn RegisterClassExA(wc: *WNDCLASSEXA) -> u16;
extern "user32" fn AdjustWindowRect(r: *RECT, style: u32, menu: i32) -> i32;
extern "user32" fn CreateWindowExA(ex: u32, cls: *u8, title: *u8, style: u32, x: i32, y: i32, w: i32, h: i32,
                                   parent: i64, menu: i64, inst: i64, param: i64) -> i64;
extern "user32" fn DestroyWindow(hwnd: i64) -> i32;
extern "user32" fn PeekMessageA(msg: *MSG, hwnd: i64, min: u32, max: u32, remove: u32) -> i32;
extern "user32" fn TranslateMessage(msg: *MSG) -> i32;
extern "user32" fn DispatchMessageA(msg: *MSG) -> i64;
extern "user32" fn DefWindowProcA(hwnd: i64, msg: u32, w: u64, l: i64) -> i64;
extern "user32" fn PostQuitMessage(code: i32);
extern "user32" fn LoadCursorA(inst: i64, name: i64) -> i64;
extern "user32" fn SetCapture(hwnd: i64) -> i64;
extern "user32" fn ReleaseCapture() -> i32;
extern "user32" fn SetWindowTextA(hwnd: i64, s: *u8) -> i32;
// C varargs, declared with the arguments of its only call (integers only)
extern "user32" fn wsprintfA(buf: *u8, fmt: *u8, ms: i32, ms_frac: i32, fps: i32, max_ms: i32, max_frac: i32,
                             n: i32, update_us: i32, submit_us: i32, vsync: *u8) -> i32;
extern fn strlen(s: *u8) -> i64;
extern fn sinf(x: f32) -> f32;
extern fn cosf(x: f32) -> f32;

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
struct D3D11_TEXTURE2D_DESC {
    Width: u32, Height: u32, MipLevels: u32, ArraySize: u32, Format: u32, SampleDesc: DXGI_SAMPLE_DESC,
    Usage: u32, BindFlags: u32, CPUAccessFlags: u32, MiscFlags: u32,
}
struct D3D11_SUBRESOURCE_DATA { pSysMem: *void, SysMemPitch: u32, SysMemSlicePitch: u32 }
struct D3D11_MAPPED_SUBRESOURCE { pData: *void, RowPitch: u32, DepthPitch: u32 }
struct D3D11_INPUT_ELEMENT_DESC {
    SemanticName: *u8, SemanticIndex: u32, Format: u32, InputSlot: u32, AlignedByteOffset: u32,
    InputSlotClass: u32, InstanceDataStepRate: u32,
}
struct D3D11_VIEWPORT { TopLeftX: f32, TopLeftY: f32, Width: f32, Height: f32, MinDepth: f32, MaxDepth: f32 }
struct D3D11_RENDER_TARGET_BLEND_DESC {
    BlendEnable: i32, SrcBlend: u32, DestBlend: u32, BlendOp: u32,
    SrcBlendAlpha: u32, DestBlendAlpha: u32, BlendOpAlpha: u32, RenderTargetWriteMask: u8,
}
struct D3D11_BLEND_DESC { AlphaToCoverageEnable: i32, IndependentBlendEnable: i32, RenderTarget: [D3D11_RENDER_TARGET_BLEND_DESC; 8] }
struct D3D11_DEPTH_STENCILOP_DESC { Fail: u32, DepthFail: u32, Pass: u32, Func: u32 }
struct D3D11_DEPTH_STENCIL_DESC {
    DepthEnable: i32, DepthWriteMask: u32, DepthFunc: u32, StencilEnable: i32, StencilReadMask: u8, StencilWriteMask: u8,
    FrontFace: D3D11_DEPTH_STENCILOP_DESC, BackFace: D3D11_DEPTH_STENCILOP_DESC,
}

const DXGI_FORMAT_R32G32B32_FLOAT: u32 = 6;
const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
const DXGI_FORMAT_D32_FLOAT: u32 = 40;
const DXGI_FORMAT_R32_FLOAT: u32 = 41;
const DXGI_FORMAT_R16_UINT: u32 = 57;
const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 0x20;
const DXGI_SWAP_EFFECT_FLIP_DISCARD: u32 = 4;
const D3D_DRIVER_TYPE_HARDWARE: u32 = 1;
const D3D_DRIVER_TYPE_WARP: u32 = 5;
const D3D11_SDK_VERSION: u32 = 7;
const D3D11_USAGE_DEFAULT: u32 = 0;
const D3D11_USAGE_IMMUTABLE: u32 = 1;
const D3D11_USAGE_DYNAMIC: u32 = 2;
const D3D11_BIND_VERTEX_BUFFER: u32 = 1;
const D3D11_BIND_INDEX_BUFFER: u32 = 2;
const D3D11_BIND_CONSTANT_BUFFER: u32 = 4;
const D3D11_BIND_DEPTH_STENCIL: u32 = 0x40;
const D3D11_CPU_ACCESS_WRITE: u32 = 0x10000;
const D3D11_INPUT_PER_INSTANCE_DATA: u32 = 1;
const D3D11_MAP_WRITE_DISCARD: u32 = 4;
const D3D11_CLEAR_DEPTH: u32 = 1;
const D3D11_COMPARISON_LESS: u32 = 2;
const D3D11_BLEND_ONE: u32 = 2;
const D3D11_BLEND_OP_ADD: u32 = 1;
const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST: u32 = 4;
const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP: u32 = 5;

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
    _4: i64,
    CreateTexture2D: fn(*Device, *D3D11_TEXTURE2D_DESC, *D3D11_SUBRESOURCE_DATA, **Unknown) -> i32, // 5
    _6: [i64; 3],
    CreateRenderTargetView: fn(*Device, *Unknown, *void, **Unknown) -> i32,         // 9
    CreateDepthStencilView: fn(*Device, *Unknown, *void, **Unknown) -> i32,         // 10
    CreateInputLayout: fn(*Device, *D3D11_INPUT_ELEMENT_DESC, u32, *u8, u64, **Unknown) -> i32, // 11
    CreateVertexShader: fn(*Device, *u8, u64, *void, **Unknown) -> i32,             // 12
    _13: [i64; 2],
    CreatePixelShader: fn(*Device, *u8, u64, *void, **Unknown) -> i32,              // 15
    _16: [i64; 4],
    CreateBlendState: fn(*Device, *D3D11_BLEND_DESC, **Unknown) -> i32,             // 20
    CreateDepthStencilState: fn(*Device, *D3D11_DEPTH_STENCIL_DESC, **Unknown) -> i32, // 21
}
struct Device { v: *DeviceVtbl }

struct ContextVtbl {
    _0: [i64; 7],
    VSSetConstantBuffers: fn(*Context, u32, u32, **Unknown),                        // 7
    _8: i64,
    PSSetShader: fn(*Context, *Unknown, *void, u32),                                // 9
    _10: i64,
    VSSetShader: fn(*Context, *Unknown, *void, u32),                                // 11
    DrawIndexed: fn(*Context, u32, u32, i32),                                       // 12
    _13: i64,
    Map: fn(*Context, *Unknown, u32, u32, u32, *D3D11_MAPPED_SUBRESOURCE) -> i32,   // 14
    Unmap: fn(*Context, *Unknown, u32),                                             // 15
    PSSetConstantBuffers: fn(*Context, u32, u32, **Unknown),                        // 16
    IASetInputLayout: fn(*Context, *Unknown),                                       // 17
    IASetVertexBuffers: fn(*Context, u32, u32, **Unknown, *u32, *u32),              // 18
    IASetIndexBuffer: fn(*Context, *Unknown, u32, u32),                             // 19
    _20: i64,
    DrawInstanced: fn(*Context, u32, u32, u32, u32),                                // 21
    _22: [i64; 2],
    IASetPrimitiveTopology: fn(*Context, u32),                                      // 24
    _25: [i64; 8],
    OMSetRenderTargets: fn(*Context, u32, **Unknown, *Unknown),                     // 33
    _34: i64,
    OMSetBlendState: fn(*Context, *Unknown, *f32, u32),                             // 35
    OMSetDepthStencilState: fn(*Context, *Unknown, u32),                            // 36
    _37: [i64; 7],
    RSSetViewports: fn(*Context, u32, *D3D11_VIEWPORT),                             // 44
    _45: [i64; 3],
    UpdateSubresource: fn(*Context, *Unknown, u32, *void, *void, u32, u32),         // 48
    _49: i64,
    ClearRenderTargetView: fn(*Context, *Unknown, *f32),                            // 50
    _51: [i64; 2],
    ClearDepthStencilView: fn(*Context, *Unknown, u32, f32, u8),                    // 53
}
struct Context { v: *ContextVtbl }

extern "d3d11" fn D3D11CreateDeviceAndSwapChain(
    adapter: i64, driver: u32, software: i64, flags: u32, levels: *u32, nlevels: u32, sdk: u32,
    desc: *DXGI_SWAP_CHAIN_DESC, swap: **SwapChain, device: **Device, level: *u32, context: **Context) -> i32;

// ---------------------------------------------------------------- vectors and matrices
// Left-handed: x right, y up, z forward. Row vectors: v * World * View * Projection.
struct Vec3 { x: f32, y: f32, z: f32 }
struct Mat4 { r: [f32x4; 4] }

inline fn vec3(x: f32, y: f32, z: f32) -> Vec3 { Vec3 { x: x, y: y, z: z } }
inline fn add(a: Vec3, b: Vec3) -> Vec3 { vec3(a.x + b.x, a.y + b.y, a.z + b.z) }
inline fn scale(a: Vec3, s: f32) -> Vec3 { vec3(a.x * s, a.y * s, a.z * s) }
inline fn dot(a: Vec3, b: Vec3) -> f32 { a.x * b.x + a.y * b.y + a.z * b.z }
inline fn cross(a: Vec3, b: Vec3) -> Vec3 { vec3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x) }
inline fn float4(a: Vec3, w: f32) -> f32x4 { f32x4(a.x, a.y, a.z, w) }

inline fn mul_row(v: f32x4, m: Mat4) -> f32x4 {
    splat::<f32x4>(v.x) * m.r[0] + splat::<f32x4>(v.y) * m.r[1] + splat::<f32x4>(v.z) * m.r[2] + splat::<f32x4>(v.w) * m.r[3]
}
fn mul(a: Mat4, b: Mat4) -> Mat4 {
    Mat4 { r: [mul_row(a.r[0], b), mul_row(a.r[1], b), mul_row(a.r[2], b), mul_row(a.r[3], b)] }
}

fn rotate_x(a: f32) -> Mat4 {
    let s = sinf(a);
    let c = cosf(a);
    Mat4 { r: [f32x4(1.0, 0.0, 0.0, 0.0), f32x4(0.0, c, s, 0.0), f32x4(0.0, -s, c, 0.0), f32x4(0.0, 0.0, 0.0, 1.0)] }
}
fn rotate_y(a: f32) -> Mat4 {
    let s = sinf(a);
    let c = cosf(a);
    Mat4 { r: [f32x4(c, 0.0, -s, 0.0), f32x4(0.0, 1.0, 0.0, 0.0), f32x4(s, 0.0, c, 0.0), f32x4(0.0, 0.0, 0.0, 1.0)] }
}
// scale, then move
fn place(size: Vec3, at: Vec3) -> Mat4 {
    Mat4 { r: [f32x4(size.x, 0.0, 0.0, 0.0), f32x4(0.0, size.y, 0.0, 0.0), f32x4(0.0, 0.0, size.z, 0.0), float4(at, 1.0)] }
}
fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let h = cosf(fov_y * 0.5) / sinf(fov_y * 0.5);
    let q = far / (far - near);
    Mat4 { r: [f32x4(h / aspect, 0.0, 0.0, 0.0), f32x4(0.0, h, 0.0, 0.0), f32x4(0.0, 0.0, q, 1.0), f32x4(0.0, 0.0, -near * q, 0.0)] }
}

// ---------------------------------------------------------------- constant data
const PARTICLES: i32 = 8192;                        // a multiple of 8
const BLOCKS: i64 = PARTICLES as i64 / 8;           // f32x8 values per array
const CUBES: i64 = 7;
const VERTICES: i32 = 6 * 4;                        // of the cube's faces
const INDICES: u32 = 6 * 6;

struct Vertex { pos: [f32; 3], normal: [f32; 3] }
struct Cube { at: Vec3, size: f32, spin: f32, tilt: f32, color: [f32; 4] }

// the constant buffers, as the shaders declare them
struct FrameConsts { view_proj: Mat4, eye: f32x4, right: f32x4, up: f32x4 }
struct ObjectConsts { world: Mat4, color: [f32; 4] }

static cubes: [Cube; CUBES] = [
    Cube { at: Vec3 { x: 0.0, y: 3.2, z: 0.0 }, size: 0.55, spin: 1.3, tilt: 0.9, color: [1.0, 0.85, 0.35, 1.0] },
    Cube { at: Vec3 { x: 4.0, y: 1.4, z: 0.0 }, size: 0.80, spin: 0.7, tilt: 0.4, color: [0.95, 0.30, 0.25, 1.0] },
    Cube { at: Vec3 { x: 2.0, y: 1.2, z: 3.5 }, size: 0.70, spin: -0.9, tilt: 0.6, color: [0.95, 0.60, 0.20, 1.0] },
    Cube { at: Vec3 { x: -2.0, y: 1.6, z: 3.5 }, size: 0.90, spin: 0.5, tilt: -0.7, color: [0.35, 0.80, 0.35, 1.0] },
    Cube { at: Vec3 { x: -4.0, y: 1.2, z: 0.0 }, size: 0.75, spin: -0.6, tilt: 0.8, color: [0.25, 0.70, 0.90, 1.0] },
    Cube { at: Vec3 { x: -2.0, y: 1.0, z: -3.5 }, size: 0.60, spin: 1.1, tilt: 0.3, color: [0.35, 0.40, 0.95, 1.0] },
    Cube { at: Vec3 { x: 2.0, y: 1.3, z: -3.5 }, size: 0.75, spin: -0.8, tilt: -0.5, color: [0.75, 0.35, 0.90, 1.0] },
];

static mesh_layout_desc: [D3D11_INPUT_ELEMENT_DESC; 2] = [
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "POSITION", Format: DXGI_FORMAT_R32G32B32_FLOAT, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "NORMAL", Format: DXGI_FORMAT_R32G32B32_FLOAT, AlignedByteOffset: 12, .. },
];
// one slot per SoA array, one value per particle (instance)
static particle_layout_desc: [D3D11_INPUT_ELEMENT_DESC; 4] = [
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "PX", Format: DXGI_FORMAT_R32_FLOAT, InputSlot: 0, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "PY", Format: DXGI_FORMAT_R32_FLOAT, InputSlot: 1, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "PZ", Format: DXGI_FORMAT_R32_FLOAT, InputSlot: 2, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "LIFE", Format: DXGI_FORMAT_R32_FLOAT, InputSlot: 3, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
];

static mesh_hlsl: *u8 = """
    cbuffer Frame : register(b0) { row_major float4x4 view_proj; float4 eye, right, up; };
    cbuffer Object : register(b1) { row_major float4x4 world; float4 color; };

    struct V {
        float4 pos : SV_Position;
        float3 at : AT;
        float3 normal : NORMAL;
    };

    V vs(float3 p : POSITION, float3 n : NORMAL) {
        V v;
        float4 at = mul(float4(p, 1), world);
        v.pos = mul(at, view_proj);
        v.at = at.xyz;
        v.normal = mul(n, (float3x3)world);
        return v;
    }

    float4 ps(V v) : SV_Target {
        float3 n = normalize(v.normal);
        float3 to_light = normalize(float3(0.4, 0.8, -0.45));
        float3 to_eye = normalize(eye.xyz - v.at);
        float diffuse = saturate(dot(n, to_light));
        float shine = pow(saturate(dot(n, normalize(to_light + to_eye))), 40) * 0.35;
        float3 c = color.rgb;
        if (color.a == 0) {     // the floor: a checkerboard
            float2 cell = floor(v.at.xz);
            c *= frac((cell.x + cell.y) * 0.5) > 0.25 ? 1.0 : 0.7;
            shine = 0;
        }
        c = c * (0.18 + 0.82 * diffuse) + shine;
        float fog = saturate((distance(eye.xyz, v.at) - 10) / 40);
        return float4(lerp(c, float3(0.03, 0.04, 0.08), fog), 1);
    }
    """;
static particle_hlsl: *u8 = """
    cbuffer Frame : register(b0) { row_major float4x4 view_proj; float4 eye, right, up; };

    struct V {
        float4 pos : SV_Position;
        float2 corner : CORNER;
        float3 color : COLOR;
    };

    // a square facing the camera; the four corners come from the vertex number
    V vs(uint id : SV_VertexID, float x : PX, float y : PY, float z : PZ, float life : LIFE) {
        V v;
        v.corner = float2(id & 1, id >> 1) * 2 - 1;
        float3 at = float3(x, y, z) + (right.xyz * v.corner.x - up.xyz * v.corner.y) * 0.035;
        v.pos = mul(float4(at, 1), view_proj);
        float t = saturate(life / 3);
        v.color = lerp(float3(0.9, 0.15, 0.05), float3(0.25, 0.55, 1.0), t) * saturate(life * 2);
        return v;
    }

    float4 ps(V v) : SV_Target {
        float d = saturate(1 - dot(v.corner, v.corner));
        return float4(v.color * d, 1);
    }
    """;
static background: [f32; 4] = [0.03, 0.04, 0.08, 1.0];
static IID_ID3D11Texture2D: GUID = GUID { a: 0x6f15aaf2, b: 0xd208, c: 0x4e89, d: [0x9a, 0xb4, 0x48, 0x95, 0x35, 0xd3, 0x4f, 0x9c] };

// ---------------------------------------------------------------- state
static mut swap: *SwapChain;
static mut device: *Device;
static mut context: *Context;
static mut target: *Unknown;                        // the view of the back buffer that is drawn to
static mut depth: *Unknown;                         // the view of the depth buffer, the same size
static mut mesh_layout: *Unknown;
static mut mesh_vs: *Unknown;
static mut mesh_ps: *Unknown;
static mut particle_layout: *Unknown;
static mut particle_vs: *Unknown;
static mut particle_ps: *Unknown;
static mut additive: *Unknown;                      // blend state: add to what is there
static mut depth_read_only: *Unknown;               // depth state: test, but do not write
static mut cube_vertices: *Unknown;
static mut cube_indices: *Unknown;
static mut particle_buffer: *Unknown;               // the arrays x, y, z, life one after another
static mut frame_buffer: *Unknown;                  // FrameConsts
static mut object_buffer: *Unknown;                 // ObjectConsts
static mut width: i32 = 1120;
static mut height: i32 = 630;
static mut minimized: bool;

struct Camera { at: Vec3, yaw: f32, pitch: f32 }
static start_camera: Camera = Camera { at: Vec3 { x: 0.0, y: 4.2, z: -11.0 }, yaw: 0.0, pitch: -0.22 };
static mut camera: Camera;
static mut keys: [bool; KEYS];                      // by virtual key code: is it down?
static mut mouse: POINT;
static mut dragging: bool;
static mut vsync: bool = true;

struct Particles {
    x: *f32x8, y: *f32x8, z: *f32x8,
    vx: *f32x8, vy: *f32x8, vz: *f32x8,
    life: *f32x8,                                   // seconds left
    seed: i32x8,
}
static mut particles: Particles;

struct Stats { since: f64, frames: i32, longest: f64, update: f64, submit: f64 }
static mut stats: Stats;
static mut last_frame: f64;
static mut time: f32;                               // seconds the scene has run

// ---------------------------------------------------------------- particles
// 8 random numbers from -1 to 1 for each step of a linear congruential generator per lane
inline fn next_seed(s: i32x8) -> i32x8 { s * 1664525 + 1013904223 }
inline fn unit(s: i32x8) -> f32x8 { s as f32x8 * 0.00000000046566129 }

fn init_particles() {
    particles = Particles {
        x: alloc::<f32x8>(BLOCKS), y: alloc::<f32x8>(BLOCKS), z: alloc::<f32x8>(BLOCKS),
        vx: alloc::<f32x8>(BLOCKS), vy: alloc::<f32x8>(BLOCKS), vz: alloc::<f32x8>(BLOCKS),
        life: alloc::<f32x8>(BLOCKS),
        seed: i32x8(0x2545F491, 0x6C078965, 0x1B873593, 0x5D588B65, 0x7FEE81B9, 0x3C6EF372, 0x05491333, 0x4F1BBCDC),
    };
    // spread the first births over the longest life, below the floor until then
    for i in 0..BLOCKS {
        particles.seed = next_seed(particles.seed);
        particles.life[i] = (unit(particles.seed) + 1.0) * 1.9;
        particles.y[i] = splat::<f32x8>(-1000.0);
    }
}

// A fountain at the origin: gravity, a swirl around the y axis, a bounce on the floor. A
// particle whose life is over starts again at the origin.
fn update_particles(dt: f32) {
    let p = particles;                              // the pointers and the seed, in registers
    let mut seed = p.seed;
    let d = splat::<f32x8>(dt);
    for i in 0..BLOCKS {
        let mut x = p.x[i];
        let mut y = p.y[i];
        let mut z = p.z[i];
        let mut vx = p.vx[i] + (-z * 2.2 - x * 1.6) * d;
        let mut vy = p.vy[i] - d * 6.0;
        let mut vz = p.vz[i] + (x * 2.2 - z * 1.6) * d;
        x += vx * d;
        y += vy * d;
        z += vz * d;
        let below = y < 0.0;
        y = select(below, -y, y);
        vy = select(below, -vy * 0.55, vy);

        let mut life = p.life[i] - d;
        let dead = life < 0.0;
        if any(dead) {
            let s1 = next_seed(seed);
            let s2 = next_seed(s1);
            let s3 = next_seed(s2);
            seed = next_seed(s3);
            let zero = splat::<f32x8>(0.0);
            x = select(dead, zero, x);
            y = select(dead, zero, y);
            z = select(dead, zero, z);
            vx = select(dead, unit(s1) * 1.8, vx);
            vy = select(dead, unit(s2) * 0.9 + 6.6, vy);
            vz = select(dead, unit(s3) * 1.8, vz);
            life = select(dead, unit(seed) * 0.8 + 3.0, life);
        }
        p.x[i] = x;
        p.y[i] = y;
        p.z[i] = z;
        p.vx[i] = vx;
        p.vy[i] = vy;
        p.vz[i] = vz;
        p.life[i] = life;
    }
    particles.seed = seed;
}

// ---------------------------------------------------------------- Direct3D
// stop with exit code `step` if a D3D call failed
fn check(hr: i32, step: u32) {
    if hr < 0 { ExitProcess(step); }
}

fn release(object: *void) {                         // any COM object starts like an Unknown
    let p = object as *Unknown;
    if p != null { p.v.Release(p); }
}

fn compile(source: *u8, entry: *u8, model: *u8, step: u32) -> *Blob {
    // looked up by hand: the DLL is d3dcompiler_47.dll but its import library is d3dcompiler.lib
    let D3DCompile = GetProcAddress(LoadLibraryA("d3dcompiler_47.dll"), "D3DCompile")
        as fn(*u8, u64, *u8, i64, i64, *u8, *u8, u32, u32, **Blob, **Blob) -> i32;
    if D3DCompile == null { ExitProcess(step); }
    let mut code: *Blob = null;
    let mut errors: *Blob = null;
    let hr = D3DCompile(source, strlen(source) as u64, null, 0, 0, entry, model, 0, 0, &code, &errors);
    if errors != null {
        OutputDebugStringA(errors.v.GetBufferPointer(errors));
        release(errors);
    }
    check(hr, step);
    code
}

// compiles `vs` and `ps` of one source, and the input layout that goes with them
fn create_shaders(source: *u8, desc: *D3D11_INPUT_ELEMENT_DESC, ndesc: u32,
                  layout: **Unknown, vertex: **Unknown, pixel: **Unknown, step: u32) {
    let vs = compile(source, "vs", "vs_4_0", step);
    let ps = compile(source, "ps", "ps_4_0", step + 1);
    let code = vs.v.GetBufferPointer(vs);
    let size = vs.v.GetBufferSize(vs);
    check(device.v.CreateVertexShader(device, code, size, null, vertex), step + 2);
    check(device.v.CreatePixelShader(device, ps.v.GetBufferPointer(ps), ps.v.GetBufferSize(ps), null, pixel), step + 3);
    check(device.v.CreateInputLayout(device, desc, ndesc, code, size, layout), step + 4);
    release(vs);
    release(ps);
}

// `data` null: a buffer that is filled later
fn create_buffer(size: u32, bind: u32, usage: u32, data: *void, out: **Unknown, step: u32) {
    let bd = D3D11_BUFFER_DESC {
        ByteWidth: size, Usage: usage, BindFlags: bind,
        CPUAccessFlags: if usage == D3D11_USAGE_DYNAMIC { D3D11_CPU_ACCESS_WRITE } else { 0 }, ..
    };
    let sd = D3D11_SUBRESOURCE_DATA { pSysMem: data, .. };
    check(device.v.CreateBuffer(device, &bd, if data == null { null } else { &sd }, out), step);
}

// 4 vertices and 2 triangles for each of the 6 faces of the cube from -1 to 1
fn create_cube() {
    let mut vertices = [Vertex { .. }; VERTICES];
    let mut indices = [0u16; INDICES];
    for f in 0..6 {
        let a = f % 3;                              // the axis of the normal
        let b = (a + 1) % 3;
        let c = (a + 2) % 3;
        let s = if f < 3 { 1.0f32 } else { -1.0 };
        for k in 0..4 {                             // clockwise, seen from outside
            let v = &vertices[f * 4 + k];
            v.normal[a] = s;
            v.pos[a] = s;
            v.pos[b] = if k == 0 || k == 3 { -s } else { s };
            v.pos[c] = if k < 2 { -1.0 } else { 1.0 };
        }
        let quad = [0, 1, 2, 0, 2, 3];
        for k in 0..6 { indices[f * 6 + k] = (f * 4 + quad[k]) as u16; }
    }
    create_buffer(size_of::<[Vertex; VERTICES]>(), D3D11_BIND_VERTEX_BUFFER, D3D11_USAGE_IMMUTABLE, &vertices[0], &cube_vertices, 40);
    create_buffer(size_of::<[u16; INDICES]>(), D3D11_BIND_INDEX_BUFFER, D3D11_USAGE_IMMUTABLE, &indices[0], &cube_indices, 41);
}

// the views of the back buffer and of a depth buffer; made again whenever the window changes size
fn create_target() {
    let mut buffer: *Unknown = null;
    check(swap.v.GetBuffer(swap, 0, &IID_ID3D11Texture2D, &buffer), 20);
    check(device.v.CreateRenderTargetView(device, buffer, null, &target), 21);
    release(buffer);

    let td = D3D11_TEXTURE2D_DESC {
        Width: width as u32, Height: height as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_D32_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, .. }, BindFlags: D3D11_BIND_DEPTH_STENCIL, ..
    };
    let mut texture: *Unknown = null;
    check(device.v.CreateTexture2D(device, &td, null, &texture), 22);
    check(device.v.CreateDepthStencilView(device, texture, null, &depth), 23);
    release(texture);
}

fn init(hwnd: i64) {
    let desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, .. },      // size 0: the window's
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, .. },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, OutputWindow: hwnd,
        Windowed: 1, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, ..
    };
    let mut hr = D3D11CreateDeviceAndSwapChain(0, D3D_DRIVER_TYPE_HARDWARE, 0, 0, null, 0, D3D11_SDK_VERSION,
                                               &desc, &swap, &device, null, &context);
    if hr < 0 {                                     // no usable GPU: Windows' software renderer
        hr = D3D11CreateDeviceAndSwapChain(0, D3D_DRIVER_TYPE_WARP, 0, 0, null, 0, D3D11_SDK_VERSION,
                                           &desc, &swap, &device, null, &context);
    }
    check(hr, 10);
    create_target();

    create_shaders(mesh_hlsl, &mesh_layout_desc[0], 2, &mesh_layout, &mesh_vs, &mesh_ps, 50);
    create_shaders(particle_hlsl, &particle_layout_desc[0], 4, &particle_layout, &particle_vs, &particle_ps, 60);
    create_cube();
    create_buffer(size_of::<FrameConsts>(), D3D11_BIND_CONSTANT_BUFFER, D3D11_USAGE_DEFAULT, null, &frame_buffer, 42);
    create_buffer(size_of::<ObjectConsts>(), D3D11_BIND_CONSTANT_BUFFER, D3D11_USAGE_DEFAULT, null, &object_buffer, 43);
    create_buffer(PARTICLES as u32 * 16, D3D11_BIND_VERTEX_BUFFER, D3D11_USAGE_DYNAMIC, null, &particle_buffer, 44);

    let mut blend = D3D11_BLEND_DESC { .. };
    blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: 1, SrcBlend: D3D11_BLEND_ONE, DestBlend: D3D11_BLEND_ONE, BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_ONE, BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: 15,
    };
    check(device.v.CreateBlendState(device, &blend, &additive), 30);
    let ds = D3D11_DEPTH_STENCIL_DESC { DepthEnable: 1, DepthFunc: D3D11_COMPARISON_LESS, .. };  // write mask 0
    check(device.v.CreateDepthStencilState(device, &ds, &depth_read_only), 31);
}

fn draw_cube(world: Mat4, color: [f32; 4]) {
    let o = ObjectConsts { world: world, color: color };
    context.v.UpdateSubresource(context, object_buffer, 0, null, &o, 0, 0);
    context.v.DrawIndexed(context, INDICES, 0, 0);
}

fn draw_particles() {
    let c = context;
    let mut map = D3D11_MAPPED_SUBRESOURCE { .. };
    check(c.v.Map(c, particle_buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, &map), 32);
    let to = map.pData as *f32x8;
    let p = particles;
    for i in 0..BLOCKS { to[i] = p.x[i]; }
    for i in 0..BLOCKS { to[BLOCKS + i] = p.y[i]; }
    for i in 0..BLOCKS { to[BLOCKS * 2 + i] = p.z[i]; }
    for i in 0..BLOCKS { to[BLOCKS * 3 + i] = p.life[i]; }
    c.v.Unmap(c, particle_buffer, 0);

    let b = particle_buffer;
    let bytes = PARTICLES as u32 * 4;               // of one array
    let buffers = [b, b, b, b];
    let strides = [4u32, 4, 4, 4];
    let offsets = [0u32, bytes, bytes * 2, bytes * 3];
    c.v.IASetVertexBuffers(c, 0, 4, &buffers[0], &strides[0], &offsets[0]);
    c.v.IASetInputLayout(c, particle_layout);
    c.v.IASetPrimitiveTopology(c, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
    c.v.VSSetShader(c, particle_vs, null, 0);
    c.v.PSSetShader(c, particle_ps, null, 0);
    c.v.OMSetBlendState(c, additive, null, 0xFFFF_FFFF);
    c.v.OMSetDepthStencilState(c, depth_read_only, 0);
    c.v.DrawInstanced(c, 4, PARTICLES as u32, 0, 0);
}

fn draw() {
    let c = context;
    let viewport = D3D11_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, .. };
    c.v.RSSetViewports(c, 1, &viewport);
    // every frame: Present unbinds a flip-model buffer
    c.v.OMSetRenderTargets(c, 1, &target, depth);
    c.v.ClearRenderTargetView(c, target, &background[0]);
    c.v.ClearDepthStencilView(c, depth, D3D11_CLEAR_DEPTH, 1.0, 0);

    // the camera: `view` turns the world so that right, up, forward become x, y, z
    let at = camera.at;
    let forward = camera_forward();
    let right = camera_right();
    let up = cross(forward, right);
    let view = Mat4 { r: [
        f32x4(right.x, up.x, forward.x, 0.0),
        f32x4(right.y, up.y, forward.y, 0.0),
        f32x4(right.z, up.z, forward.z, 0.0),
        f32x4(-dot(at, right), -dot(at, up), -dot(at, forward), 1.0),
    ] };
    let projection = perspective(0.9, width as f32 / height as f32, 0.1, 100.0);
    let frame = FrameConsts { view_proj: mul(view, projection), eye: float4(at, 1.0), right: float4(right, 0.0), up: float4(up, 0.0) };
    c.v.UpdateSubresource(c, frame_buffer, 0, null, &frame, 0, 0);

    // solid things first
    let stride: u32 = size_of::<Vertex>();
    let offset: u32 = 0;
    c.v.IASetVertexBuffers(c, 0, 1, &cube_vertices, &stride, &offset);
    c.v.IASetIndexBuffer(c, cube_indices, DXGI_FORMAT_R16_UINT, 0);
    c.v.IASetInputLayout(c, mesh_layout);
    c.v.IASetPrimitiveTopology(c, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c.v.VSSetShader(c, mesh_vs, null, 0);
    c.v.PSSetShader(c, mesh_ps, null, 0);
    let buffers = [frame_buffer, object_buffer];
    c.v.VSSetConstantBuffers(c, 0, 2, &buffers[0]);
    c.v.PSSetConstantBuffers(c, 0, 2, &buffers[0]);
    c.v.OMSetBlendState(c, null, null, 0xFFFF_FFFF);
    c.v.OMSetDepthStencilState(c, null, 0);

    draw_cube(place(vec3(14.0, 0.1, 14.0), vec3(0.0, -0.1, 0.0)), [0.42, 0.45, 0.52, 0.0]);   // the floor
    for i in 0..CUBES {
        let q = &cubes[i];
        let turn = mul(rotate_x(time * q.tilt), rotate_y(time * q.spin));
        draw_cube(mul(turn, place(vec3(q.size, q.size, q.size), q.at)), q.color);
    }

    draw_particles();
}

fn resize(w: i32, h: i32) {
    width = w;
    height = h;
    // nothing may refer to the old buffers
    context.v.OMSetRenderTargets(context, 0, null, null);
    release(target);
    release(depth);
    target = null;
    depth = null;
    check(swap.v.ResizeBuffers(swap, 0, w as u32, h as u32, 0, 0), 24);
    create_target();
}

// ---------------------------------------------------------------- the camera and the frame
fn camera_forward() -> Vec3 {
    let c = cosf(camera.pitch);
    vec3(sinf(camera.yaw) * c, sinf(camera.pitch), cosf(camera.yaw) * c)
}
fn camera_right() -> Vec3 { vec3(cosf(camera.yaw), 0.0, -sinf(camera.yaw)) }

fn look(yaw: f32, pitch: f32) {
    camera.yaw += yaw;
    camera.pitch = max(min(camera.pitch + pitch, 1.5), -1.5);
}

// 1, 0 or -1: which of two opposite keys is down
fn axis(plus: i32, minus: i32) -> f32 {
    (if keys[plus] { 1.0f32 } else { 0.0 }) - (if keys[minus] { 1.0 } else { 0.0 })
}

fn move_camera(dt: f32) {
    look(axis(VK_RIGHT, VK_LEFT) * dt * 1.5, axis(VK_UP, VK_DOWN) * dt * 1.5);
    let speed = if keys[VK_SHIFT] { 15.0f32 } else { 5.0 } * dt;
    let step = add(scale(camera_forward(), axis(KEY_W, KEY_S)), scale(camera_right(), axis(KEY_D, KEY_A)));
    camera.at = add(camera.at, scale(step, speed));
    camera.at.y = max(camera.at.y + axis(KEY_E, KEY_Q) * speed, 0.3);     // stay above the floor
}

fn show_stats(hwnd: i64, now: f64) {
    let n = stats.frames as f64;
    let mean = ((now - stats.since) / n * 100000.0) as i32;     // in 1/100 ms
    let longest = (stats.longest * 100000.0) as i32;
    let mut text: [u8; 200] = [0; 200];
    wsprintfA(&text[0], "koto scene - %d.%02d ms (%d fps, longest %d.%02d ms) - %d particles: update %d us - draw calls %d us - vsync %s",
              mean / 100, mean % 100, (n / (now - stats.since) + 0.5) as i32, longest / 100, longest % 100,
              PARTICLES, (stats.update / n * 1000000.0) as i32, (stats.submit / n * 1000000.0) as i32, if vsync { "on" } else { "off" });
    SetWindowTextA(hwnd, &text[0]);
    stats = Stats { since: now, .. };
}

fn frame(hwnd: i64) {
    let now = clock();
    let elapsed = now - last_frame;
    last_frame = now;
    let dt = min(elapsed, 0.05) as f32;             // no jump after the window was dragged
    time += dt;

    move_camera(dt);
    let t0 = clock();
    update_particles(dt);
    let t1 = clock();
    draw();
    let t2 = clock();
    check(swap.v.Present(swap, if vsync { 1 } else { 0 }, 0), 33);

    stats.frames += 1;
    stats.longest = max(stats.longest, elapsed);
    stats.update += t1 - t0;
    stats.submit += t2 - t1;
    if now - stats.since > 0.5 { show_stats(hwnd, now); }
}

extern fn wndproc(hwnd: i64, msg: u32, wp: u64, lp: i64) -> i64 {
    if msg == WM_SIZE {
        let w = lp as u16 as i32;
        let h = (lp >> 16) as u16 as i32;
        minimized = w == 0 || h == 0;
        // the first WM_SIZE comes before the swap chain exists
        if swap != null && !minimized {
            resize(w, h);
            frame(hwnd);
        }
        return 0;
    }
    if msg == WM_KEYDOWN {
        if wp == VK_ESCAPE { DestroyWindow(hwnd); }
        if wp == KEY_V && !keys[wp] { vsync = !vsync; }
        if wp == KEY_R { camera = start_camera; }
        keys[wp & 255] = true;
        return 0;
    }
    if msg == WM_KEYUP {
        keys[wp & 255] = false;
        return 0;
    }
    if msg == WM_KILLFOCUS {                        // the key-up messages go to another window
        keys = [false; KEYS];
        dragging = false;
        return 0;
    }
    if msg == WM_LBUTTONDOWN || msg == WM_LBUTTONUP || msg == WM_MOUSEMOVE {
        let p = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
        if msg == WM_LBUTTONDOWN {
            dragging = true;
            SetCapture(hwnd);
        } else if msg == WM_LBUTTONUP {
            dragging = false;
            ReleaseCapture();
        } else if dragging {
            look((p.x - mouse.x) as f32 * 0.005, (mouse.y - p.y) as f32 * 0.005);
        }
        mouse = p;
        return 0;
    }
    if msg == WM_MOUSEWHEEL {                       // 120 per notch, in the high half of wParam
        let notches = (wp >> 16) as i16 as f32 / 120.0;
        camera.at = add(camera.at, scale(camera_forward(), notches));
        camera.at.y = max(camera.at.y, 0.3);
        return 0;
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcA(hwnd, msg, wp, lp)
}

fn main() -> i64 {
    let inst = GetModuleHandleA(null);
    let wc = WNDCLASSEXA {
        cbSize: size_of::<WNDCLASSEXA>(), lpfnWndProc: wndproc, hInstance: inst,
        hCursor: LoadCursorA(0, IDC_ARROW), lpszClassName: "koto_scene", ..
    };
    if RegisterClassExA(&wc) == 0 { return 1; }
    let r = RECT { right: width, bottom: height, .. };
    AdjustWindowRect(&r, WS_OVERLAPPEDWINDOW, 0);
    let hwnd = CreateWindowExA(0, "koto_scene", "koto scene", WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                               CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, 0, 0, inst, 0);
    if hwnd == 0 { return 2; }
    init_particles();
    init(hwnd);
    camera = start_camera;
    last_frame = clock();
    stats.since = last_frame;

    let mut msg = MSG { .. };
    while msg.message != WM_QUIT {
        if PeekMessageA(&msg, 0, 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageA(&msg);
        } else if minimized {
            Sleep(20);
        } else {
            frame(hwnd);
        }
    }

    // in reverse order of creation; the device goes last
    let objects = [additive, depth_read_only, particle_buffer, object_buffer, frame_buffer, cube_indices, cube_vertices,
                   particle_ps, particle_vs, particle_layout, mesh_ps, mesh_vs, mesh_layout, depth, target];
    for i in 0..15 { release(objects[i]); }
    release(swap);
    release(context);
    release(device);
    msg.wParam as i64
}
