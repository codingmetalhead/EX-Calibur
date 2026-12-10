//! Presenta el lienzo BGRA al escritorio con un swapchain DXGI + interop GDI.
//! En Windows 11 el dibujo GDI puro no se compone (Progman/WorkerW tienen
//! WS_EX_NOREDIRECTIONBITMAP); un swapchain si lo hace, como hacia mpv.

use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{
    SetBrushOrgEx, SetStretchBltMode, StretchBlt, HALFTONE, SRCCOPY,
};

use crate::win::Canvas;

pub struct Renderer {
    swap: IDXGISwapChain,
    _device: ID3D11Device,
    _ctx: ID3D11DeviceContext,
    pub w: u32,
    pub h: u32,
}

impl Renderer {
    pub unsafe fn new(hwnd: HWND, w: u32, h: u32) -> Option<Renderer> {
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: w,
                Height: h,
                RefreshRate: DXGI_RATIONAL {
                    Numerator: 0,
                    Denominator: 0,
                },
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED,
                Scaling: DXGI_MODE_SCALING_UNSPECIFIED,
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 1,
            OutputWindow: hwnd,
            Windowed: BOOL(1),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: DXGI_SWAP_CHAIN_FLAG_GDI_COMPATIBLE.0 as u32,
        };

        let levels = [
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
            D3D_FEATURE_LEVEL_9_3,
        ];

        let mut swap: Option<IDXGISwapChain> = None;
        let mut device: Option<ID3D11Device> = None;
        let mut ctx: Option<ID3D11DeviceContext> = None;
        let mut flevel = D3D_FEATURE_LEVEL_9_3;

        let hr = D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swap),
            Some(&mut device),
            Some(&mut flevel),
            Some(&mut ctx),
        );
        if hr.is_err() {
            return None;
        }

        Some(Renderer {
            swap: swap?,
            _device: device?,
            _ctx: ctx?,
            w,
            h,
        })
    }

    /// Copia el lienzo `src` (sw x sh) al backbuffer escalandolo al tamano del
    /// swapchain y lo presenta.
    pub unsafe fn present(&self, src: &Canvas, sw: u32, sh: u32) -> Result<(), &'static str> {
        let surface: IDXGISurface1 = self.swap.GetBuffer(0).map_err(|_| "GetBuffer")?;
        let dc = match surface.GetDC(BOOL(0)) {
            Ok(d) => d,
            Err(e) => {
                crate::config::log(&format!("GetDC hr=0x{:08X}", e.code().0 as u32));
                return Err("GetDC");
            }
        };
        let _ = SetStretchBltMode(dc, HALFTONE);
        let _ = SetBrushOrgEx(dc, 0, 0, None);
        let _ = StretchBlt(
            dc,
            0,
            0,
            self.w as i32,
            self.h as i32,
            src.dc(),
            0,
            0,
            sw as i32,
            sh as i32,
            SRCCOPY,
        );
        let _ = surface.ReleaseDC(None);
        self.swap.Present(0, DXGI_PRESENT(0)).ok().map_err(|_| "Present")
    }
}
