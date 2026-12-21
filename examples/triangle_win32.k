// Written by `koto bind triangle.k` from windows.h, d3d11.h, string.h (Windows SDK 10.0.26100.0).
// Do not edit: change triangle.k and run it again.

type HBRUSH = *HBRUSH__;
type HCURSOR = *HICON__;
type HICON = *HICON__;
type HINSTANCE = *HINSTANCE__;
type HMENU = *HMENU__;
type HMODULE = *HINSTANCE__;
type HWND = *HWND__;
type ID3DBlob = ID3D10Blob;

struct D3D11_RENDER_TARGET_VIEW_DESC;
struct HBRUSH__;
struct HICON__;
struct HINSTANCE__;
struct HMENU__;
struct HWND__;
struct ID3D11ClassInstance;
struct ID3D11ClassLinkage;
struct ID3D11DepthStencilView;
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
    _4: [i64; 5],
    CreateRenderTargetView: fn(*ID3D11Device, *ID3D11Resource, *D3D11_RENDER_TARGET_VIEW_DESC, **ID3D11RenderTargetView) -> i32, // 9
    _10: i64,
    CreateInputLayout: fn(*ID3D11Device, *D3D11_INPUT_ELEMENT_DESC, u32, *void, u64, **ID3D11InputLayout) -> i32, // 11
    CreateVertexShader: fn(*ID3D11Device, *void, u64, *ID3D11ClassLinkage, **ID3D11VertexShader) -> i32, // 12
    _13: [i64; 2],
    CreatePixelShader: fn(*ID3D11Device, *void, u64, *ID3D11ClassLinkage, **ID3D11PixelShader) -> i32, // 15
    _16: [i64; 27],
}
struct ID3D11Device { lpVtbl: *ID3D11DeviceVtbl }
struct ID3D11DeviceContextVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11DeviceContext) -> u32, // 2
    _3: [i64; 6],
    PSSetShader: fn(*ID3D11DeviceContext, *ID3D11PixelShader, **ID3D11ClassInstance, u32), // 9
    _10: i64,
    VSSetShader: fn(*ID3D11DeviceContext, *ID3D11VertexShader, **ID3D11ClassInstance, u32), // 11
    _12: i64,
    Draw: fn(*ID3D11DeviceContext, u32, u32), // 13
    _14: [i64; 3],
    IASetInputLayout: fn(*ID3D11DeviceContext, *ID3D11InputLayout), // 17
    IASetVertexBuffers: fn(*ID3D11DeviceContext, u32, u32, **ID3D11Buffer, *u32, *u32), // 18
    _19: [i64; 5],
    IASetPrimitiveTopology: fn(*ID3D11DeviceContext, i32), // 24
    _25: [i64; 8],
    OMSetRenderTargets: fn(*ID3D11DeviceContext, u32, **ID3D11RenderTargetView, *ID3D11DepthStencilView), // 33
    _34: [i64; 10],
    RSSetViewports: fn(*ID3D11DeviceContext, u32, *D3D11_VIEWPORT), // 44
    _45: [i64; 5],
    ClearRenderTargetView: fn(*ID3D11DeviceContext, *ID3D11RenderTargetView, *f32), // 50
    _51: [i64; 64],
}
struct ID3D11DeviceContext { lpVtbl: *ID3D11DeviceContextVtbl }
struct ID3D11RenderTargetViewVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11RenderTargetView) -> u32, // 2
    _3: [i64; 6],
}
struct ID3D11RenderTargetView { lpVtbl: *ID3D11RenderTargetViewVtbl }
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
struct ID3D11BufferVtbl {
    _0: [i64; 2],
    Release: fn(*ID3D11Buffer) -> u32, // 2
    _3: [i64; 8],
}
struct ID3D11Buffer { lpVtbl: *ID3D11BufferVtbl }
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
struct GUID { Data1: u32, Data2: u16, Data3: u16, Data4: [u8; 8] }
struct DXGI_RATIONAL { Numerator: u32, Denominator: u32 }
struct DXGI_MODE_DESC { Width: u32, Height: u32, RefreshRate: DXGI_RATIONAL, Format: i32, ScanlineOrdering: i32, Scaling: i32 }
struct DXGI_SAMPLE_DESC { Count: u32, Quality: u32 }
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
struct D3D11_BUFFER_DESC {
    ByteWidth: u32,
    Usage: i32,
    BindFlags: u32,
    CPUAccessFlags: u32,
    MiscFlags: u32,
    StructureByteStride: u32,
}
struct D3D11_SUBRESOURCE_DATA { pSysMem: *void, SysMemPitch: u32, SysMemSlicePitch: u32 }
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
struct POINT { x: i32, y: i32 }
struct MSG { hwnd: HWND, message: u32, wParam: u64, lParam: i64, time: u32, pt: POINT }

const CW_USEDEFAULT = -2147483648; // 0x80000000
const D3D11_BIND_VERTEX_BUFFER = 1;
const D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST = 4;
const D3D11_SDK_VERSION = 7;
const D3D11_USAGE_IMMUTABLE = 1;
const D3D_DRIVER_TYPE_HARDWARE = 1;
const D3D_DRIVER_TYPE_WARP = 5;
const DXGI_FORMAT_R32G32B32_FLOAT = 6;
const DXGI_FORMAT_R32G32_FLOAT = 16;
const DXGI_FORMAT_R8G8B8A8_UNORM = 28;
const DXGI_SWAP_EFFECT_FLIP_DISCARD = 4;
const DXGI_USAGE_RENDER_TARGET_OUTPUT = 32;
const IDC_ARROW = 0x7F00;
const WM_DESTROY = 2;
const WM_PAINT = 15;
const WM_SIZE = 5;
const WS_OVERLAPPEDWINDOW = 0xCF0000;
const WS_VISIBLE = 0x10000000;

static IID_ID3D11Texture2D: GUID = GUID { Data1: 0x6f15aaf2, Data2: 0xd208, Data3: 0x4e89, Data4: [0x9a, 0xb4, 0x48, 0x95, 0x35, 0xd3, 0x4f, 0x9c] };

extern fn strlen(_Str: *u8) -> u64;
extern "d3d11" fn D3D11CreateDeviceAndSwapChain(pAdapter: *IDXGIAdapter, DriverType: i32, Software: HMODULE, Flags: u32, pFeatureLevels: *i32, FeatureLevels: u32, SDKVersion: u32, pSwapChainDesc: *DXGI_SWAP_CHAIN_DESC, ppSwapChain: **IDXGISwapChain, ppDevice: **ID3D11Device, pFeatureLevel: *i32, ppImmediateContext: **ID3D11DeviceContext) -> i32;
extern "kernel32" fn ExitProcess(uExitCode: u32) -> !;
extern "kernel32" fn GetModuleHandleA(lpModuleName: *u8) -> HMODULE;
extern "kernel32" fn GetProcAddress(hModule: HMODULE, lpProcName: *u8) -> fn() -> i64;
extern "kernel32" fn LoadLibraryA(lpLibFileName: *u8) -> HMODULE;
extern "kernel32" fn OutputDebugStringA(lpOutputString: *u8);
extern "user32" fn AdjustWindowRect(lpRect: *RECT, dwStyle: u32, bMenu: i32) -> i32;
extern "user32" fn CreateWindowExA(dwExStyle: u32, lpClassName: *u8, lpWindowName: *u8, dwStyle: u32, X: i32, Y: i32, nWidth: i32, nHeight: i32, hWndParent: HWND, hMenu: HMENU, hInstance: HINSTANCE, lpParam: *void) -> HWND;
extern "user32" fn DefWindowProcA(hWnd: HWND, Msg: u32, wParam: u64, lParam: i64) -> i64;
extern "user32" fn DispatchMessageA(lpMsg: *MSG) -> i64;
extern "user32" fn GetMessageA(lpMsg: *MSG, hWnd: HWND, wMsgFilterMin: u32, wMsgFilterMax: u32) -> i32;
extern "user32" fn LoadCursorA(hInstance: HINSTANCE, lpCursorName: *u8) -> HCURSOR;
extern "user32" fn PostQuitMessage(nExitCode: i32);
extern "user32" fn RegisterClassExA(_0: *WNDCLASSEXA) -> u16;
extern "user32" fn TranslateMessage(lpMsg: *MSG) -> i32;
extern "user32" fn ValidateRect(hWnd: HWND, lpRect: *RECT) -> i32;
