// Drawing for swarm.k with Direct3D 11: everything is a box, and all boxes of a frame go to the GPU in one buffer.
//   let boxes = begin();                           // the buffer of this frame, as a slice
//   boxes[0] = Box { .. };
//   finish(count, on_glass, camera_x, camera_z, vsync);
//
// The last `on_glass` boxes are not in the world but on the screen: x goes from -50 * width / height to 50 * width / height, y from
// -50 (bottom) to 50, and one with a smaller z is in front of the others.
//
// How COM objects are declared and called is explained in triangle.k. A call that fails ends the program with the number of the
// step (see `check`).

use "swarm_win32.k" from "windows.h", "d3d11.h", "string.h";

const MAX_BOXES: i64 = 1 << 17;
const VERTICES: i32 = 6 * 4;                        // of the cube's faces
const INDICES: u32 = 6 * 6;
const COT_HALF_FOV: f32 = 2.3652;                   // 1 / tan(0.4): the camera sees 0.8 radians from bottom to top
// the camera is always in the same place, seen from the player
const EYE_UP: f32 = 23.0;
const EYE_BACK: f32 = 12.0;
// so it sees this much of the floor (in x, see `sees_x`)
const SEES_BACK: f32 = -10.2;
const SEES_FRONT: f32 = 16.0;

struct Vec3 { x: f32, y: f32, z: f32 }
struct Mat4 { r: [f32x4; 4] }
struct Vertex { pos: [f32; 3], normal: [f32; 3] }

struct Box {
    at: Vec3,                                       // the center
    half: Vec3,                                     // half the size
    face_x: f32, face_z: f32,                       // where its z axis points: a vector of length 1
    color: u32,                                     // 0xAABBGGRR; A is 0 for the floor
}

// the constant buffer, as the shaders declare it
struct Frame { view_proj: Mat4, eye: f32x4 }

static cube_layout_desc: [D3D11_INPUT_ELEMENT_DESC; 6] = [
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "POSITION", Format: DXGI_FORMAT_R32G32B32_FLOAT, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "NORMAL", Format: DXGI_FORMAT_R32G32B32_FLOAT, AlignedByteOffset: 12, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "AT", Format: DXGI_FORMAT_R32G32B32_FLOAT, InputSlot: 1, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "HALF", Format: DXGI_FORMAT_R32G32B32_FLOAT, InputSlot: 1, AlignedByteOffset: 12, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "FACE", Format: DXGI_FORMAT_R32G32_FLOAT, InputSlot: 1, AlignedByteOffset: 24, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
    D3D11_INPUT_ELEMENT_DESC { SemanticName: "COLOR", Format: DXGI_FORMAT_R8G8B8A8_UNORM, InputSlot: 1, AlignedByteOffset: 32, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1, .. },
];

static hlsl: *u8 = """
    cbuffer Frame : register(b0) { row_major float4x4 view_proj; float4 eye; };

    struct V {
        float4 pos : SV_Position;
        float3 at : AT;
        float3 normal : NORMAL;
        float4 color : COLOR;
    };

    // turned around the y axis, so that z becomes `face`
    float3 turn(float3 p, float2 face) {
        return float3(p.x * face.y + p.z * face.x, p.y, p.z * face.y - p.x * face.x);
    }

    V vs(float3 p : POSITION, float3 n : NORMAL, float3 at : AT, float3 size : HALF, float2 face : FACE, float4 color : COLOR) {
        V v;
        v.at = at + turn(p * size, face);
        v.pos = mul(float4(v.at, 1), view_proj);
        v.normal = turn(n, face);
        v.color = color;
        return v;
    }

    float4 ps(V v) : SV_Target {
        float3 n = normalize(v.normal);
        float3 to_light = normalize(float3(0.4, 0.8, -0.45));
        float3 to_eye = normalize(eye.xyz - v.at);
        float shine = pow(saturate(dot(n, normalize(to_light + to_eye))), 40) * 0.25;
        float3 c = v.color.rgb;
        if (eye.w == 0) return float4(c, 1);    // on the screen
        if (v.color.a == 0) {       // the floor: a checkerboard with cells of 2 x 2
            float2 cell = floor(v.at.xz * 0.5);
            c *= frac((cell.x + cell.y) * 0.5) > 0.25 ? 1.0 : 0.82;
            shine = 0;
        }
        return float4(c * (0.3 + 0.7 * saturate(dot(n, to_light))) + shine, 1);
    }
    """;
static background: [f32; 4] = [0.02, 0.025, 0.05, 1.0];

static mut swap: *IDXGISwapChain;
static mut device: *ID3D11Device;
static mut context: *ID3D11DeviceContext;
static mut target: *ID3D11RenderTargetView;         // the view of the back buffer that is drawn to
static mut depth: *ID3D11DepthStencilView;          // the view of the depth buffer, the same size
static mut layout: *ID3D11InputLayout;
static mut vertex_shader: *ID3D11VertexShader;
static mut pixel_shader: *ID3D11PixelShader;
static mut cube_vertices: *ID3D11Buffer;
static mut cube_indices: *ID3D11Buffer;
static mut box_buffer: *ID3D11Buffer;               // MAX_BOXES of Box
static mut frame_buffer: *ID3D11Buffer;             // Frame
static mut width: i32;
static mut height: i32;

// ---------------------------------------------------------------- vectors and matrices
// Left-handed: x right, y up, z forward. Row vectors: v * View * Projection.
inline fn vec3(x: f32, y: f32, z: f32) -> Vec3 { Vec3 { x: x, y: y, z: z } }
inline fn dot(a: Vec3, b: Vec3) -> f32 { a.x * b.x + a.y * b.y + a.z * b.z }

inline fn mul_row(v: f32x4, m: Mat4) -> f32x4 {
    splat::<f32x4>(v.x) * m.r[0] + splat::<f32x4>(v.y) * m.r[1] + splat::<f32x4>(v.z) * m.r[2] + splat::<f32x4>(v.w) * m.r[3]
}
fn mul(a: Mat4, b: Mat4) -> Mat4 {
    Mat4 { r: [mul_row(a.r[0], b), mul_row(a.r[1], b), mul_row(a.r[2], b), mul_row(a.r[3], b)] }
}
fn perspective(aspect: f32, near: f32, far: f32) -> Mat4 {
    let h = COT_HALF_FOV;
    let q = far / (far - near);
    Mat4 { r: [f32x4(h / aspect, 0.0, 0.0, 0.0), f32x4(0.0, h, 0.0, 0.0), f32x4(0.0, 0.0, q, 1.0), f32x4(0.0, 0.0, -near * q, 0.0)] }
}
// from `at`, down at an angle, with x to the right
fn look(at: Vec3) -> Mat4 {
    let long = sqrt(EYE_UP * EYE_UP + EYE_BACK * EYE_BACK);
    let forward = vec3(0.0, -EYE_UP / long, EYE_BACK / long);
    let up = vec3(0.0, forward.z, -forward.y);
    Mat4 { r: [
        f32x4(1.0, 0.0, 0.0, 0.0),
        f32x4(0.0, up.y, forward.y, 0.0),
        f32x4(0.0, up.z, forward.z, 0.0),
        f32x4(-at.x, -dot(at, up), -dot(at, forward), 1.0),
    ] }
}

// ---------------------------------------------------------------- making things
// stop with exit code `step` if a D3D call failed
fn check(hr: i32, step: u32) {
    if hr < 0 {
        print("step {} failed: HRESULT 0x{:08x}", step, hr);
        ExitProcess(step);
    }
}

fn release(object: *void) {                         // any COM object starts like an IUnknown
    let p = object as *IUnknown;
    if p != null { p.lpVtbl.Release(p); }
}

fn compile(entry: *u8, model: *u8, step: u32) -> *ID3DBlob {
    // looked up by hand: the DLL is d3dcompiler_47.dll but its import library is d3dcompiler.lib
    let D3DCompile = GetProcAddress(LoadLibraryA("d3dcompiler_47.dll"), "D3DCompile")
        as fn(*u8, u64, *u8, *void, *IUnknown, *u8, *u8, u32, u32, **ID3DBlob, **ID3DBlob) -> i32;
    if D3DCompile == null { ExitProcess(step); }
    let mut code: *ID3DBlob = null;
    let mut errors: *ID3DBlob = null;
    let hr = D3DCompile(hlsl, strlen(hlsl), null, null, null, entry, model, 0, 0, &code, &errors);
    if errors != null {
        print("{}", errors.lpVtbl.GetBufferPointer(errors) as *u8);
        release(errors);
    }
    check(hr, step);
    code
}

fn create_shaders() {
    let vs = compile("vs", "vs_4_0", 50);
    let ps = compile("ps", "ps_4_0", 51);
    let code = vs.lpVtbl.GetBufferPointer(vs);
    let size = vs.lpVtbl.GetBufferSize(vs);
    check(device.lpVtbl.CreateVertexShader(device, code, size, null, &vertex_shader), 52);
    check(device.lpVtbl.CreatePixelShader(device, ps.lpVtbl.GetBufferPointer(ps), ps.lpVtbl.GetBufferSize(ps), null, &pixel_shader), 53);
    let desc = cube_layout_desc[..];
    check(device.lpVtbl.CreateInputLayout(device, desc.ptr, desc.len as u32, code, size, &layout), 54);
    release(vs);
    release(ps);
}

// `data` null: a buffer that is filled later
fn create_buffer(size: u32, bind: u32, usage: i32, data: *void, out: **ID3D11Buffer, step: u32) {
    let bd = D3D11_BUFFER_DESC {
        ByteWidth: size, Usage: usage, BindFlags: bind,
        CPUAccessFlags: if usage == D3D11_USAGE_DYNAMIC { D3D11_CPU_ACCESS_WRITE } else { 0 }, ..
    };
    let sd = D3D11_SUBRESOURCE_DATA { pSysMem: data, .. };
    check(device.lpVtbl.CreateBuffer(device, &bd, if data == null { null } else { &sd }, out), step);
}

// 4 vertices and 2 triangles for each of the 6 faces of the cube from -1 to 1
fn create_cube() {
    let mut vertices = [Vertex { .. }; VERTICES];
    let mut indices = [0; INDICES];
    for f in 0..6 {
        let a = f % 3;                              // the axis of the normal
        let b = (a + 1) % 3;
        let c = (a + 2) % 3;
        let s = if f < 3 { 1.0 } else { -1.0 };
        for k in 0..4 {                             // clockwise, seen from outside
            let v = &vertices[f * 4 + k];
            v.normal[a] = s;
            v.pos[a] = s;
            v.pos[b] = if k == 0 || k == 3 { -s } else { s };
            v.pos[c] = if k < 2 { -1.0 } else { 1.0 };
        }
        for k in 0.., q in [0, 1, 2, 0, 2, 3] { indices[f * 6 + k] = (f * 4 + q) as u16; }
    }
    create_buffer(size_of::<[Vertex; VERTICES]>(), D3D11_BIND_VERTEX_BUFFER, D3D11_USAGE_IMMUTABLE, &vertices[0], &cube_vertices, 40);
    create_buffer(size_of::<[u16; INDICES]>(), D3D11_BIND_INDEX_BUFFER, D3D11_USAGE_IMMUTABLE, &indices[0], &cube_indices, 41);
}

// the views of the back buffer and of a depth buffer; made again whenever the window changes size
fn create_target() {
    let mut buffer: *ID3D11Texture2D = null;
    check(swap.lpVtbl.GetBuffer(swap, 0, &IID_ID3D11Texture2D, &buffer as **void), 20);
    check(device.lpVtbl.CreateRenderTargetView(device, buffer as *ID3D11Resource, null, &target), 21);
    release(buffer);

    let td = D3D11_TEXTURE2D_DESC {
        Width: width as u32, Height: height as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_D32_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, .. }, BindFlags: D3D11_BIND_DEPTH_STENCIL, ..
    };
    let mut texture: *ID3D11Texture2D = null;
    check(device.lpVtbl.CreateTexture2D(device, &td, null, &texture), 22);
    check(device.lpVtbl.CreateDepthStencilView(device, texture as *ID3D11Resource, null, &depth), 23);
    release(texture);
}

fn init(hwnd: HWND, w: i32, h: i32) {
    width = w;
    height = h;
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
    create_shaders();
    create_cube();
    create_buffer(size_of::<Frame>(), D3D11_BIND_CONSTANT_BUFFER, D3D11_USAGE_DEFAULT, null, &frame_buffer, 42);
    create_buffer(MAX_BOXES as u32 * size_of::<Box>(), D3D11_BIND_VERTEX_BUFFER, D3D11_USAGE_DYNAMIC, null, &box_buffer, 43);
}

fn ready() -> bool { swap != null }

// half the width of the screen, where half the height is 50
fn glass_x() -> f32 { 50.0 * width as f32 / height as f32 }

// how far the camera sees to each side, at the far end
fn sees_x() -> f32 { 33.4 / COT_HALF_FOV * width as f32 / height as f32 }

fn resize(w: i32, h: i32) {
    width = w;
    height = h;
    // nothing may refer to the old buffers
    context.lpVtbl.OMSetRenderTargets(context, 0, null, null);
    release(target);
    release(depth);
    target = null;
    depth = null;
    check(swap.lpVtbl.ResizeBuffers(swap, 0, w as u32, h as u32, 0, 0), 24);
    create_target();
}

// in reverse order of creation; the device goes last
fn close() {
    for o in [box_buffer as *void, frame_buffer, cube_indices, cube_vertices, layout, pixel_shader, vertex_shader, depth, target] {
        release(o);
    }
    release(swap);
    release(context);
    release(device);
}

// ---------------------------------------------------------------- a frame
// Room for the boxes of this frame. It is memory that is slow to read: only write to it, from the start on.
fn begin() -> [Box] {
    let mut map = D3D11_MAPPED_SUBRESOURCE { .. };
    check(context.lpVtbl.Map(context, box_buffer as *ID3D11Resource, 0, D3D11_MAP_WRITE_DISCARD, 0, &map), 32);
    (map.pData as *Box)[0..MAX_BOXES]
}

fn set_frame(f: Frame) {
    context.lpVtbl.UpdateSubresource(context, frame_buffer as *ID3D11Resource, 0, null, &f, 0, 0);
}

// Draws the first `count` boxes, the last `on_glass` of them on the screen, and shows the frame.
fn finish(count: i64, on_glass: i64, camera_x: f32, camera_z: f32, vsync: bool) {
    let c = context;
    c.lpVtbl.Unmap(c, box_buffer as *ID3D11Resource, 0);

    let viewport = D3D11_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, .. };
    c.lpVtbl.RSSetViewports(c, 1, &viewport);
    // every frame: Present unbinds a flip-model buffer
    c.lpVtbl.OMSetRenderTargets(c, 1, &target, depth);
    c.lpVtbl.ClearRenderTargetView(c, target, &background[0]);
    c.lpVtbl.ClearDepthStencilView(c, depth, D3D11_CLEAR_DEPTH, 1.0, 0);

    let eye = vec3(camera_x, EYE_UP, camera_z - EYE_BACK);
    let aspect = width as f32 / height as f32;
    set_frame(Frame { view_proj: mul(look(eye), perspective(aspect, 1.0, 100.0)), eye: f32x4(eye.x, eye.y, eye.z, 1.0) });

    let buffers = [cube_vertices, box_buffer];
    let strides = [size_of::<Vertex>() as u32, size_of::<Box>()];
    let offsets = [0u32, 0];
    c.lpVtbl.IASetVertexBuffers(c, 0, 2, &buffers[0], &strides[0], &offsets[0]);
    c.lpVtbl.IASetIndexBuffer(c, cube_indices, DXGI_FORMAT_R16_UINT, 0);
    c.lpVtbl.IASetInputLayout(c, layout);
    c.lpVtbl.IASetPrimitiveTopology(c, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    c.lpVtbl.VSSetShader(c, vertex_shader, null, 0);
    c.lpVtbl.PSSetShader(c, pixel_shader, null, 0);
    c.lpVtbl.VSSetConstantBuffers(c, 0, 1, &frame_buffer);
    c.lpVtbl.PSSetConstantBuffers(c, 0, 1, &frame_buffer);
    let in_world = (count - on_glass) as u32;
    c.lpVtbl.DrawIndexedInstanced(c, INDICES, in_world, 0, 0, 0);

    // depths so small that the world, which begins at a distance of 1, is behind them
    set_frame(Frame { view_proj: Mat4 { r: [
        f32x4(0.02 / aspect, 0.0, 0.0, 0.0),
        f32x4(0.0, 0.02, 0.0, 0.0),
        f32x4(0.0, 0.0, 0.00001, 0.0),
        f32x4(0.0, 0.0, 0.0001, 1.0),
    ] }, eye: splat::<f32x4>(0.0) });
    c.lpVtbl.DrawIndexedInstanced(c, INDICES, on_glass as u32, 0, 0, in_world);
    check(swap.lpVtbl.Present(swap, if vsync { 1 } else { 0 }, 0), 33);
}
