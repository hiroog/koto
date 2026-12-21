// Written by `koto bind scene.k` from windows.h, d3d11.h, math.h, string.h (Windows SDK 10.0.26100.0).
// Do not edit: change scene.k and run it again.

type HBRUSH = *HBRUSH__;
type HCURSOR = *HICON__;
type HICON = *HICON__;
type HINSTANCE = *HINSTANCE__;
type HMENU = *HMENU__;
type HMODULE = *HINSTANCE__;
type HWND = *HWND__;
type ID3DBlob = ID3D10Blob;

struct D3D11_BOX;
struct D3D11_DEPTH_STENCIL_VIEW_DESC;
struct D3D11_RENDER_TARGET_VIEW_DESC;
struct HBRUSH__;
struct HICON__;
struct HINSTANCE__;
struct HMENU__;
struct HWND__;
struct ID3D11ClassInstance;
struct ID3D11ClassLinkage;
struct IDXGIAdapter;

struct D3D11_INPUT_ELEMENT_DESC {
    SemanticName: *u8,
    SemanticIndex: u32,
    Format: i32,
    InputSlot: u32,
    AlignedByteOffset: u32,
    InputSlotClass: i32,
    InstanceDataStepRate: u32,
}
struct IDXGISwapChainVtbl {
    _0: [i64; 2],
    Release: fn(*IDXGISwapChain) -> u32, // 2
    _3: [i64; 5],
    Present: fn(*IDXGISwapChain, u32, u32) -> i32, // 8
    GetBuffer: fn(*IDXGISwapChain, u32, *GUID, **void) -> i32, // 9
    _10: [i64; 3],
    ResizeBuffers: fn(*IDXGISwapChain, u32, u32, u32, i32, u32) -> i32, // 13
    _14: [i64; 4],
}
struct IDXGISwapChain { lpVtbl: *IDXGISwapChainVtbl }
struct ID3D11DeviceVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11Device) -> u32, // 2
    CreateBuffer: fn(*ID3D11Device, *D3D11_BUFFER_DESC, *D3D11_SUBRESOURCE_DATA, **ID3D11Buffer) -> i32, // 3
    _4: i64,
    CreateTexture2D: fn(*ID3D11Device, *D3D11_TEXTURE2D_DESC, *D3D11_SUBRESOURCE_DATA, **ID3D11Texture2D) -> i32, // 5
    _6: [i64; 3],
    CreateRenderTargetView: fn(*ID3D11Device, *ID3D11Resource, *D3D11_RENDER_TARGET_VIEW_DESC, **ID3D11RenderTargetView) -> i32, // 9
    CreateDepthStencilView: fn(*ID3D11Device, *ID3D11Resource, *D3D11_DEPTH_STENCIL_VIEW_DESC, **ID3D11DepthStencilView) -> i32, // 10
    CreateInputLayout: fn(*ID3D11Device, *D3D11_INPUT_ELEMENT_DESC, u32, *void, u64, **ID3D11InputLayout) -> i32, // 11
    CreateVertexShader: fn(*ID3D11Device, *void, u64, *ID3D11ClassLinkage, **ID3D11VertexShader) -> i32, // 12
    _13: [i64; 2],
    CreatePixelShader: fn(*ID3D11Device, *void, u64, *ID3D11ClassLinkage, **ID3D11PixelShader) -> i32, // 15
    _16: [i64; 4],
    CreateBlendState: fn(*ID3D11Device, *D3D11_BLEND_DESC, **ID3D11BlendState) -> i32, // 20
    CreateDepthStencilState: fn(*ID3D11Device, *D3D11_DEPTH_STENCIL_DESC, **ID3D11DepthStencilState) -> i32, // 21
    _22: [i64; 21],
}
struct ID3D11Device { lpVtbl: *ID3D11DeviceVtbl }
struct ID3D11DeviceContextVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11DeviceContext) -> u32, // 2
    _3: [i64; 4],
    VSSetConstantBuffers: fn(*ID3D11DeviceContext, u32, u32, **ID3D11Buffer), // 7
    _8: i64,
    PSSetShader: fn(*ID3D11DeviceContext, *ID3D11PixelShader, **ID3D11ClassInstance, u32), // 9
    _10: i64,
    VSSetShader: fn(*ID3D11DeviceContext, *ID3D11VertexShader, **ID3D11ClassInstance, u32), // 11
    DrawIndexed: fn(*ID3D11DeviceContext, u32, u32, i32), // 12
    _13: i64,
    Map: fn(*ID3D11DeviceContext, *ID3D11Resource, u32, i32, u32, *D3D11_MAPPED_SUBRESOURCE) -> i32, // 14
    Unmap: fn(*ID3D11DeviceContext, *ID3D11Resource, u32), // 15
    PSSetConstantBuffers: fn(*ID3D11DeviceContext, u32, u32, **ID3D11Buffer), // 16
    IASetInputLayout: fn(*ID3D11DeviceContext, *ID3D11InputLayout), // 17
    IASetVertexBuffers: fn(*ID3D11DeviceContext, u32, u32, **ID3D11Buffer, *u32, *u32), // 18
    IASetIndexBuffer: fn(*ID3D11DeviceContext, *ID3D11Buffer, i32, u32), // 19
    _20: i64,
    DrawInstanced: fn(*ID3D11DeviceContext, u32, u32, u32, u32), // 21
    _22: [i64; 2],
    IASetPrimitiveTopology: fn(*ID3D11DeviceContext, i32), // 24
    _25: [i64; 8],
    OMSetRenderTargets: fn(*ID3D11DeviceContext, u32, **ID3D11RenderTargetView, *ID3D11DepthStencilView), // 33
    _34: i64,
    OMSetBlendState: fn(*ID3D11DeviceContext, *ID3D11BlendState, *f32, u32), // 35
    OMSetDepthStencilState: fn(*ID3D11DeviceContext, *ID3D11DepthStencilState, u32), // 36
    _37: [i64; 7],
    RSSetViewports: fn(*ID3D11DeviceContext, u32, *D3D11_VIEWPORT), // 44
    _45: [i64; 3],
    UpdateSubresource: fn(*ID3D11DeviceContext, *ID3D11Resource, u32, *D3D11_BOX, *void, u32, u32), // 48
    _49: i64,
    ClearRenderTargetView: fn(*ID3D11DeviceContext, *ID3D11RenderTargetView, *f32), // 50
    _51: [i64; 2],
    ClearDepthStencilView: fn(*ID3D11DeviceContext, *ID3D11DepthStencilView, u32, f32, u8), // 53
    _54: [i64; 61],
}
struct ID3D11DeviceContext { lpVtbl: *ID3D11DeviceContextVtbl }
struct ID3D11RenderTargetViewVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11RenderTargetView) -> u32, // 2
    _3: [i64; 6],
}
struct ID3D11RenderTargetView { lpVtbl: *ID3D11RenderTargetViewVtbl }
struct ID3D11DepthStencilViewVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11DepthStencilView) -> u32, // 2
    _3: [i64; 6],
}
struct ID3D11DepthStencilView { lpVtbl: *ID3D11DepthStencilViewVtbl }
struct ID3D11InputLayoutVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11InputLayout) -> u32, // 2
    _3: [i64; 4],
}
struct ID3D11InputLayout { lpVtbl: *ID3D11InputLayoutVtbl }
struct ID3D11VertexShaderVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11VertexShader) -> u32, // 2
    _3: [i64; 4],
}
struct ID3D11VertexShader { lpVtbl: *ID3D11VertexShaderVtbl }
struct ID3D11PixelShaderVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11PixelShader) -> u32, // 2
    _3: [i64; 4],
}
struct ID3D11PixelShader { lpVtbl: *ID3D11PixelShaderVtbl }
struct ID3D11BlendStateVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11BlendState) -> u32, // 2
    _3: [i64; 5],
}
struct ID3D11BlendState { lpVtbl: *ID3D11BlendStateVtbl }
struct ID3D11DepthStencilStateVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11DepthStencilState) -> u32, // 2
    _3: [i64; 5],
}
struct ID3D11DepthStencilState { lpVtbl: *ID3D11DepthStencilStateVtbl }
struct ID3D11BufferVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11Buffer) -> u32, // 2
    _3: [i64; 8],
}
struct ID3D11Buffer { lpVtbl: *ID3D11BufferVtbl }
struct POINT { x: i32, y: i32 }
struct IUnknownVtbl {
    _0: [i64; 2],
    Release: fn(*IUnknown) -> u32, // 2
}
struct IUnknown { lpVtbl: *IUnknownVtbl }
struct ID3D10BlobVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D10Blob) -> u32, // 2
    GetBufferPointer: fn(*ID3D10Blob) -> *void, // 3
    GetBufferSize: fn(*ID3D10Blob) -> u64, // 4
}
struct ID3D10Blob { lpVtbl: *ID3D10BlobVtbl }
struct D3D11_BUFFER_DESC {
    ByteWidth: u32,
    Usage: i32,
    BindFlags: u32,
    CPUAccessFlags: u32,
    MiscFlags: u32,
    StructureByteStride: u32,
}
struct D3D11_SUBRESOURCE_DATA { pSysMem: *void, SysMemPitch: u32, SysMemSlicePitch: u32 }
struct ID3D11Texture2DVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11Texture2D) -> u32, // 2
    _3: [i64; 8],
}
struct ID3D11Texture2D { lpVtbl: *ID3D11Texture2DVtbl }
struct ID3D11ResourceVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11Resource) -> u32, // 2
    _3: [i64; 7],
}
struct ID3D11Resource { lpVtbl: *ID3D11ResourceVtbl }
struct DXGI_SAMPLE_DESC { Count: u32, Quality: u32 }
struct D3D11_TEXTURE2D_DESC {
    Width: u32,
    Height: u32,
    MipLevels: u32,
    ArraySize: u32,
    Format: i32,
    SampleDesc: DXGI_SAMPLE_DESC,
    Usage: i32,
    BindFlags: u32,
    CPUAccessFlags: u32,
    MiscFlags: u32,
}
struct GUID { Data1: u32, Data2: u16, Data3: u16, Data4: [u8; 8] }
struct DXGI_RATIONAL { Numerator: u32, Denominator: u32 }
struct DXGI_MODE_DESC { Width: u32, Height: u32, RefreshRate: DXGI_RATIONAL, Format: i32, ScanlineOrdering: i32, Scaling: i32 }
struct DXGI_SWAP_CHAIN_DESC {
    BufferDesc: DXGI_MODE_DESC,
    SampleDesc: DXGI_SAMPLE_DESC,
    BufferUsage: u32,
    BufferCount: u32,
    OutputWindow: HWND,
    Windowed: i32,
    SwapEffect: i32,
    Flags: u32,
}
struct D3D11_RENDER_TARGET_BLEND_DESC {
    BlendEnable: i32,
    SrcBlend: i32,
    DestBlend: i32,
    BlendOp: i32,
    SrcBlendAlpha: i32,
    DestBlendAlpha: i32,
    BlendOpAlpha: i32,
    RenderTargetWriteMask: u8,
}
struct D3D11_BLEND_DESC {
    AlphaToCoverageEnable: i32,
    IndependentBlendEnable: i32,
    RenderTarget: [D3D11_RENDER_TARGET_BLEND_DESC; 8],
}
struct D3D11_DEPTH_STENCILOP_DESC { StencilFailOp: i32, StencilDepthFailOp: i32, StencilPassOp: i32, StencilFunc: i32 }
struct D3D11_DEPTH_STENCIL_DESC {
    DepthEnable: i32,
    DepthWriteMask: i32,
    DepthFunc: i32,
    StencilEnable: i32,
    StencilReadMask: u8,
    StencilWriteMask: u8,
    FrontFace: D3D11_DEPTH_STENCILOP_DESC,
    BackFace: D3D11_DEPTH_STENCILOP_DESC,
}
struct D3D11_MAPPED_SUBRESOURCE { pData: *void, RowPitch: u32, DepthPitch: u32 }
struct D3D11_VIEWPORT { TopLeftX: f32, TopLeftY: f32, Width: f32, Height: f32, MinDepth: f32, MaxDepth: f32 }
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
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
struct MSG { hwnd: HWND, message: u32, wParam: u64, lParam: i64, time: u32, pt: POINT }

const CW_USEDEFAULT = -2147483648; // 0x80000000
const D3D11_BIND_CONSTANT_BUFFER = 4;
const D3D11_BIND_DEPTH_STENCIL = 64;
const D3D11_BIND_INDEX_BUFFER = 2;
const D3D11_BIND_VERTEX_BUFFER = 1;
const D3D11_BLEND_ONE = 2;
const D3D11_BLEND_OP_ADD = 1;
const D3D11_CLEAR_DEPTH = 1;
const D3D11_COMPARISON_LESS = 2;
const D3D11_CPU_ACCESS_WRITE = 0x10000;
const D3D11_INPUT_PER_INSTANCE_DATA = 1;
const D3D11_MAP_WRITE_DISCARD = 4;
const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST = 4;
const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP = 5;
const D3D11_SDK_VERSION = 7;
const D3D11_USAGE_DEFAULT = 0;
const D3D11_USAGE_DYNAMIC = 2;
const D3D11_USAGE_IMMUTABLE = 1;
const D3D_DRIVER_TYPE_HARDWARE = 1;
const D3D_DRIVER_TYPE_WARP = 5;
const DXGI_FORMAT_D32_FLOAT = 40;
const DXGI_FORMAT_R16_UINT = 57;
const DXGI_FORMAT_R32G32B32_FLOAT = 6;
const DXGI_FORMAT_R32_FLOAT = 41;
const DXGI_FORMAT_R8G8B8A8_UNORM = 28;
const DXGI_SWAP_EFFECT_FLIP_DISCARD = 4;
const DXGI_USAGE_RENDER_TARGET_OUTPUT = 32;
const IDC_ARROW = 0x7F00;
const PM_REMOVE = 1;
const VK_DOWN = 40;
const VK_ESCAPE = 27;
const VK_LEFT = 37;
const VK_RIGHT = 39;
const VK_SHIFT = 16;
const VK_UP = 38;
const WM_DESTROY = 2;
const WM_KEYDOWN = 0x100;
const WM_KEYUP = 0x101;
const WM_KILLFOCUS = 8;
const WM_LBUTTONDOWN = 0x201;
const WM_LBUTTONUP = 0x202;
const WM_MOUSEMOVE = 0x200;
const WM_MOUSEWHEEL = 0x20A;
const WM_QUIT = 18;
const WM_SIZE = 5;
const WS_OVERLAPPEDWINDOW = 0xCF0000;
const WS_VISIBLE = 0x10000000;

static IID_ID3D11Texture2D: GUID = GUID { Data1: 0x6f15aaf2, Data2: 0xd208, Data3: 0x4e89, Data4: [0x9a, 0xb4, 0x48, 0x95, 0x35, 0xd3, 0x4f, 0x9c] };

extern fn cosf(_X: f32) -> f32;
extern fn sinf(_X: f32) -> f32;
extern fn strlen(_Str: *u8) -> u64;
extern "d3d11" fn D3D11CreateDeviceAndSwapChain(pAdapter: *IDXGIAdapter, DriverType: i32, Software: HMODULE, Flags: u32, pFeatureLevels: *i32, FeatureLevels: u32, SDKVersion: u32, pSwapChainDesc: *DXGI_SWAP_CHAIN_DESC, ppSwapChain: **IDXGISwapChain, ppDevice: **ID3D11Device, pFeatureLevel: *i32, ppImmediateContext: **ID3D11DeviceContext) -> i32;
extern "kernel32" fn ExitProcess(uExitCode: u32) -> !;
extern "kernel32" fn GetModuleHandleA(lpModuleName: *u8) -> HMODULE;
extern "kernel32" fn GetProcAddress(hModule: HMODULE, lpProcName: *u8) -> fn() -> i64;
extern "kernel32" fn LoadLibraryA(lpLibFileName: *u8) -> HMODULE;
extern "kernel32" fn Sleep(dwMilliseconds: u32);
extern "user32" fn AdjustWindowRect(lpRect: *RECT, dwStyle: u32, bMenu: i32) -> i32;
extern "user32" fn CreateWindowExA(dwExStyle: u32, lpClassName: *u8, lpWindowName: *u8, dwStyle: u32, X: i32, Y: i32, nWidth: i32, nHeight: i32, hWndParent: HWND, hMenu: HMENU, hInstance: HINSTANCE, lpParam: *void) -> HWND;
extern "user32" fn DefWindowProcA(hWnd: HWND, Msg: u32, wParam: u64, lParam: i64) -> i64;
extern "user32" fn DestroyWindow(hWnd: HWND) -> i32;
extern "user32" fn DispatchMessageA(lpMsg: *MSG) -> i64;
extern "user32" fn LoadCursorA(hInstance: HINSTANCE, lpCursorName: *u8) -> HCURSOR;
extern "user32" fn PeekMessageA(lpMsg: *MSG, hWnd: HWND, wMsgFilterMin: u32, wMsgFilterMax: u32, wRemoveMsg: u32) -> i32;
extern "user32" fn PostQuitMessage(nExitCode: i32);
extern "user32" fn RegisterClassExA(_0: *WNDCLASSEXA) -> u16;
extern "user32" fn ReleaseCapture() -> i32;
extern "user32" fn SetCapture(hWnd: HWND) -> HWND;
extern "user32" fn SetWindowTextA(hWnd: HWND, lpString: *u8) -> i32;
extern "user32" fn TranslateMessage(lpMsg: *MSG) -> i32;
