//! Tiny D3D11 renderer: one instanced uber-shader batch, an off-screen stage and a camera pass.
use crate::text::{Atlas, ATLAS};
use windows::core::{Interface, Result, PCSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

pub type Col = [f32; 4];
pub const fn rgb(h: u32) -> Col { rgba(h, 1.0) }
pub const fn rgba(h: u32, a: f32) -> Col {
    [((h >> 16) & 255) as f32 / 255.0, ((h >> 8) & 255) as f32 / 255.0, (h & 255) as f32 / 255.0, a]
}
pub fn fade(c: Col, a: f32) -> Col { [c[0], c[1], c[2], c[3] * a] }
pub fn mix(a: Col, b: Col, t: f32) -> Col { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) }

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Inst { pub rect: [f32; 4], pub uv: [f32; 4], pub col: Col, pub col2: Col, pub p0: [f32; 4], pub p1: [f32; 4] }

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self { Rect { x, y, w, h } }
    pub fn has(&self, p: (f32, f32)) -> bool { p.0 >= self.x && p.1 >= self.y && p.0 < self.x + self.w && p.1 < self.y + self.h }
    pub fn cx(&self) -> f32 { self.x + self.w * 0.5 }
    pub fn cy(&self) -> f32 { self.y + self.h * 0.5 }
    pub fn grow(&self, d: f32) -> Rect { Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d) }
}

#[derive(Default)]
pub struct Batch { pub v: Vec<Inst>, segs: Vec<(usize, Option<Rect>)> }
impl Batch {
    pub fn clear(&mut self) { self.v.clear(); self.segs.clear(); }
    pub fn clip(&mut self, r: Option<Rect>) { self.segs.push((self.v.len(), r)); }
    pub fn push(&mut self, i: Inst) { self.v.push(i) }
    fn base(k: f32, r: Rect, col: Col) -> Inst { Inst { rect: [r.cx(), r.cy(), r.w, r.h], col, p0: [k, 0.0, 0.0, 0.0], ..Default::default() } }
    pub fn rect(&mut self, r: Rect, col: Col) { self.v.push(Self::base(0.0, r, col)) }
    pub fn round(&mut self, r: Rect, rad: f32, col: Col) { let mut i = Self::base(0.0, r, col); i.p0[1] = rad; self.v.push(i) }
    /// `skew` is dx/dy: the top edge leans right.
    pub fn slab(&mut self, r: Rect, skew: f32, col: Col) { let mut i = Self::base(0.0, r, col); i.p1[1] = skew; self.v.push(i) }
    pub fn slab_stroke(&mut self, r: Rect, skew: f32, w: f32, col: Col) { let mut i = Self::base(0.0, r, col); i.p1[1] = skew; i.p1[3] = w; self.v.push(i) }
    pub fn shadow(&mut self, r: Rect, soft: f32, col: Col) { let mut i = Self::base(0.0, r, col); i.p1[2] = soft; self.v.push(i) }
    pub fn dot(&mut self, x: f32, y: f32, d: f32, soft: f32, col: Col) { let mut i = Self::base(3.0, Rect::new(x - d / 2.0, y - d / 2.0, d, d), col); i.p1[2] = soft; self.v.push(i) }
    pub fn icon(&mut self, id: u32, cx: f32, cy: f32, s: f32, col: Col) { let mut i = Self::base(8.0, Rect::new(cx - s / 2.0, cy - s / 2.0, s, s), col); i.p0[1] = id as f32; self.v.push(i) }
    pub fn thumb(&mut self, r: Rect, skew: f32, uv: [f32; 4], gray: f32, bg: Col, a: f32) {
        let mut i = Self::base(4.0, r, [1.0, 1.0, 1.0, a]); i.uv = uv; i.col2 = bg; i.p1 = [0.0, skew, gray, 0.0]; self.v.push(i)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Post { pub res: [f32; 2], pub blur: [f32; 2], pub shift: [f32; 2], pub chroma: f32, pub zoom: f32, pub rot: f32, pub invert: f32, pub grain: f32, pub time: f32, pub flash: Col, pub desat: Col }
impl Default for Post {
    fn default() -> Self { Post { res: [1.0; 2], blur: [0.0; 2], shift: [0.0; 2], chroma: 0.0, zoom: 1.0, rot: 0.0, invert: 0.0, grain: 0.0, time: 0.0, flash: [0.0; 4], desat: [0.0; 4] } }
}

pub struct Image { pub w: u32, pub h: u32, pub px: Vec<u8> }
impl Image {
    /// Empty share of the width on the left, measured where the words are.
    pub fn inset(&self) -> f32 {
        let (w, h) = (self.w as usize, self.h as usize); if w * h == 0 { return 0.0; }
        let mut v: Vec<usize> = (h / 5..h * 4 / 5).step_by(4).map(|y| (0..w).step_by(2).find(|x| self.px[(y * w + x) * 4 + 3] > 110).unwrap_or(w)).collect(); v.sort_unstable();
        v.get(v.len() / 8).map_or(0.0, |x| *x as f32 / w as f32)
    }
    pub fn load(p: &std::path::Path) -> Option<Image> {
        let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(p).ok()?));
        d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut r = d.read_info().ok()?;
        let mut b = vec![0; r.output_buffer_size()];
        let i = r.next_frame(&mut b).ok()?;
        b.truncate(i.buffer_size());
        let px = match i.color_type {
            png::ColorType::Rgba => b,
            png::ColorType::GrayscaleAlpha => b.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            png::ColorType::Rgb => b.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::Grayscale => b.iter().flat_map(|&c| [c, c, c, 255]).collect(),
            _ => return None,
        };
        Some(Image { w: i.width, h: i.height, px })
    }
    pub fn save(&self, p: &std::path::Path) -> Option<()> {
        let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(p).ok()?), self.w, self.h);
        e.set_color(png::ColorType::Rgba); e.set_depth(png::BitDepth::Eight);
        e.write_header().ok()?.write_image_data(&self.px).ok()
    }
}

struct Target { rtv: ID3D11RenderTargetView, srv: Option<ID3D11ShaderResourceView>, tex: ID3D11Texture2D }

pub struct Gfx {
    dev: ID3D11Device, ctx: ID3D11DeviceContext,
    swap: Option<IDXGISwapChain2>, pub wait: HANDLE,
    back: Option<Target>, stage: Option<Target>,
    vs: ID3D11VertexShader, ps: ID3D11PixelShader, pvs: ID3D11VertexShader, pps: ID3D11PixelShader, layout: ID3D11InputLayout,
    vb: ID3D11Buffer, cap: usize, cb: ID3D11Buffer, pcb: ID3D11Buffer,
    smp: ID3D11SamplerState, blend: ID3D11BlendState, rast: ID3D11RasterizerState,
    atlas: ID3D11Texture2D, srvs: [Option<ID3D11ShaderResourceView>; 4],
    pub w: u32, pub h: u32,
}

const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

impl Gfx {
    pub fn new(hwnd: Option<HWND>, w: u32, h: u32) -> Result<Gfx> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            let lv = [D3D_FEATURE_LEVEL_11_0];
            let mk = |t, dev: &mut Option<ID3D11Device>, ctx: &mut Option<ID3D11DeviceContext>| {
                D3D11CreateDevice(None, t, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, Some(&lv), D3D11_SDK_VERSION, Some(dev), None, Some(ctx))
            };
            if mk(D3D_DRIVER_TYPE_HARDWARE, &mut dev, &mut ctx).is_err() { mk(D3D_DRIVER_TYPE_WARP, &mut dev, &mut ctx)?; }
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            let xd: IDXGIDevice1 = dev.cast()?;
            let _ = xd.SetGPUThreadPriority(-7); // the game always goes first on the GPU
            let _ = xd.SetMaximumFrameLatency(1);

            let (bvs, bps) = (include_bytes!(concat!(env!("OUT_DIR"), "/batch_vs.cso")), include_bytes!(concat!(env!("OUT_DIR"), "/batch_ps.cso")));
            let (qvs, qps) = (include_bytes!(concat!(env!("OUT_DIR"), "/post_vs.cso")), include_bytes!(concat!(env!("OUT_DIR"), "/post_ps.cso")));
            let (mut vs, mut ps, mut pvs, mut pps, mut layout) = (None, None, None, None, None);
            dev.CreateVertexShader(bvs, None, Some(&mut vs))?;
            dev.CreatePixelShader(bps, None, Some(&mut ps))?;
            dev.CreateVertexShader(qvs, None, Some(&mut pvs))?;
            dev.CreatePixelShader(qps, None, Some(&mut pps))?;
            let el: Vec<_> = (0..6).map(|i| D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(b"A\0".as_ptr()), SemanticIndex: i, Format: DXGI_FORMAT_R32G32B32A32_FLOAT, InputSlot: 0,
                AlignedByteOffset: i * 16, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1,
            }).collect();
            dev.CreateInputLayout(&el, bvs, Some(&mut layout))?;
            let cap = 2048;
            let vb = Self::buf(&dev, cap * size_of::<Inst>(), D3D11_BIND_VERTEX_BUFFER)?;
            let cb = Self::buf(&dev, 16, D3D11_BIND_CONSTANT_BUFFER)?;
            let pcb = Self::buf(&dev, size_of::<Post>(), D3D11_BIND_CONSTANT_BUFFER)?;
            let (mut smp, mut blend, mut rast) = (None, None, None);
            dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut smp))?;
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: D3D11_BLEND_SRC_ALPHA, DestBlend: D3D11_BLEND_INV_SRC_ALPHA, BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA, BlendOpAlpha: D3D11_BLEND_OP_ADD, RenderTargetWriteMask: 15 };
            dev.CreateBlendState(&bd, Some(&mut blend))?;
            dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() }, Some(&mut rast))?;
            let (atlas, asrv) = Self::texture(&dev, ATLAS as u32, ATLAS as u32, DXGI_FORMAT_R8_UNORM, None)?;

            let mut g = Gfx { dev, ctx, swap: None, wait: HANDLE::default(), back: None, stage: None, vs: vs.unwrap(), ps: ps.unwrap(), pvs: pvs.unwrap(), pps: pps.unwrap(), layout: layout.unwrap(), vb, cap, cb, pcb, smp: smp.unwrap(), blend: blend.unwrap(), rast: rast.unwrap(), atlas, srvs: [Some(asrv), None, None, None], w: w.max(8), h: h.max(8) };
            if let Some(hwnd) = hwnd {
                let f: IDXGIFactory2 = xd.GetAdapter()?.GetParent()?;
                let d = DXGI_SWAP_CHAIN_DESC1 { Width: g.w, Height: g.h, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, Scaling: DXGI_SCALING_NONE, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, AlphaMode: DXGI_ALPHA_MODE_IGNORE, Flags: SWAP_FLAGS.0 as u32, ..Default::default() };
                let s: IDXGISwapChain2 = f.CreateSwapChainForHwnd(&g.dev, hwnd, &d, None, None)?.cast()?;
                let _ = f.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
                s.SetMaximumFrameLatency(1)?;
                g.wait = s.GetFrameLatencyWaitableObject();
                g.swap = Some(s);
            }
            g.targets()?;
            Ok(g)
        }
    }
    unsafe fn buf(dev: &ID3D11Device, n: usize, bind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
        let mut b = None;
        dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: n as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: bind.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }, None, Some(&mut b))?;
        Ok(b.unwrap())
    }
    unsafe fn texture(dev: &ID3D11Device, w: u32, h: u32, f: DXGI_FORMAT, px: Option<&[u8]>) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
        let (mut t, mut s) = (None, None);
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: f, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
        let init = px.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr() as _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
        dev.CreateTexture2D(&d, init.as_ref().map(|i| i as *const _), Some(&mut t))?;
        let t = t.unwrap();
        dev.CreateShaderResourceView(&t, None, Some(&mut s))?;
        Ok((t, s.unwrap()))
    }
    unsafe fn target(&self) -> Result<Target> {
        let mut t = None;
        self.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: self.w, Height: self.h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() }, None, Some(&mut t))?;
        let tex = t.unwrap();
        let (mut rtv, mut srv) = (None, None);
        self.dev.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
        self.dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
        Ok(Target { rtv: rtv.unwrap(), srv, tex })
    }
    unsafe fn targets(&mut self) -> Result<()> {
        self.stage = Some(self.target()?);
        self.back = Some(match &self.swap {
            Some(s) => {
                let tex: ID3D11Texture2D = s.GetBuffer(0)?;
                let mut rtv = None;
                self.dev.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
                Target { rtv: rtv.unwrap(), srv: None, tex }
            }
            None => self.target()?,
        });
        Ok(())
    }
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        let (w, h) = (w.max(8), h.max(8));
        if (w, h) == (self.w, self.h) { return Ok(()); }
        unsafe {
            self.ctx.OMSetRenderTargets(None, None);
            self.back = None; self.stage = None;
            (self.w, self.h) = (w, h);
            if let Some(s) = &self.swap { s.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, SWAP_FLAGS)?; }
            self.targets()
        }
    }
    /// slot 1/2 = characters, 3 = thumbnails
    pub fn set_image(&mut self, slot: usize, im: Option<&Image>) { self.srvs[slot] = im.and_then(|i| unsafe { self.mipped(i).ok() }); }
    unsafe fn mipped(&self, i: &Image) -> Result<ID3D11ShaderResourceView> {
        let (mut t, mut s) = (None, None);
        self.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: i.w, Height: i.h, MipLevels: 4, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32, ..Default::default() }, None, Some(&mut t))?;
        let t: ID3D11Texture2D = t.unwrap();
        self.ctx.UpdateSubresource(&t, 0, None, i.px.as_ptr() as _, i.w * 4, 0);
        self.dev.CreateShaderResourceView(&t, None, Some(&mut s))?;
        let s: ID3D11ShaderResourceView = s.unwrap(); self.ctx.GenerateMips(&s); Ok(s)
    }
    pub fn swap_chars(&mut self) { self.srvs.swap(1, 2) }
    unsafe fn write<T>(&self, b: &ID3D11Buffer, d: &[T]) {
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        if self.ctx.Map(b, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
            std::ptr::copy_nonoverlapping(d.as_ptr() as *const u8, m.pData as *mut u8, std::mem::size_of_val(d));
            self.ctx.Unmap(b, 0);
        }
    }
    unsafe fn draw(&mut self, b: &Batch, time: f32) {
        if b.v.is_empty() { return; }
        if b.v.len() > self.cap {
            self.cap = b.v.len().next_power_of_two();
            if let Ok(v) = Self::buf(&self.dev, self.cap * size_of::<Inst>(), D3D11_BIND_VERTEX_BUFFER) { self.vb = v } else { return }
        }
        self.write(&self.vb, &b.v);
        self.write(&self.cb, &[self.w as f32, self.h as f32, time, 0.0]);
        let c = &self.ctx;
        c.IASetInputLayout(&self.layout);
        c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        c.IASetVertexBuffers(0, 1, Some(&Some(self.vb.clone())), Some(&(size_of::<Inst>() as u32)), Some(&0));
        c.VSSetShader(&self.vs, None); c.PSSetShader(&self.ps, None);
        c.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())])); c.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
        c.PSSetShaderResources(0, Some(&self.srvs)); c.PSSetSamplers(0, Some(&[Some(self.smp.clone())]));
        c.OMSetBlendState(&self.blend, None, !0); c.RSSetState(&self.rast);
        let full = Rect::new(0.0, 0.0, self.w as f32, self.h as f32);
        let mut segs = vec![(0usize, None)]; segs.extend(b.segs.iter().copied());
        for (k, (s, r)) in segs.iter().enumerate() {
            let e = segs.get(k + 1).map_or(b.v.len(), |n| n.0);
            if e <= *s { continue; }
            let r = r.unwrap_or(full);
            c.RSSetScissorRects(Some(&[RECT { left: r.x.max(0.0) as i32, top: r.y.max(0.0) as i32, right: (r.x + r.w) as i32, bottom: (r.y + r.h) as i32 }]));
            c.DrawInstanced(4, (e - s) as u32, 0, *s as u32);
        }
    }
    pub fn frame(&mut self, atlas: &mut Atlas, stage: &Batch, ui: &Batch, mut post: Post, time: f32) {
        unsafe {
            for u in atlas.take_uploads() {
                let b = D3D11_BOX { left: u.x, top: u.y, front: 0, right: u.x + u.w, bottom: u.y + u.h, back: 1 };
                self.ctx.UpdateSubresource(&self.atlas, 0, Some(&b), u.px.as_ptr() as _, u.w, 0);
            }
            let (Some(st), Some(bk)) = (self.stage.as_ref(), self.back.as_ref()) else { return };
            let (strv, ssrv, brtv) = (st.rtv.clone(), st.srv.clone(), bk.rtv.clone());
            self.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: self.w as f32, Height: self.h as f32, MaxDepth: 1.0, ..Default::default() }]));
            self.ctx.PSSetShaderResources(0, Some(&[None, None, None, None]));
            self.ctx.OMSetRenderTargets(Some(&[Some(strv)]), None);
            self.draw(stage, time);
            self.ctx.OMSetRenderTargets(Some(&[Some(brtv)]), None);
            post.res = [self.w as f32, self.h as f32];
            self.write(&self.pcb, &[post]);
            let c = &self.ctx;
            c.OMSetBlendState(None, None, !0);
            c.RSSetScissorRects(Some(&[RECT { left: 0, top: 0, right: self.w as i32, bottom: self.h as i32 }]));
            c.IASetInputLayout(None); c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.pvs, None); c.PSSetShader(&self.pps, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.pcb.clone())]));
            c.PSSetShaderResources(0, Some(&[ssrv])); c.PSSetSamplers(0, Some(&[Some(self.smp.clone())]));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None]));
            self.draw(ui, time);
        }
    }
    pub fn present(&self, interval: u32) -> bool {
        match &self.swap { Some(s) => unsafe { s.Present(interval, DXGI_PRESENT(0)).is_ok() }, None => true }
    }
    pub fn grab(&self) -> Option<Image> {
        unsafe {
            let src = &self.back.as_ref()?.tex;
            let mut d = D3D11_TEXTURE2D_DESC::default(); src.GetDesc(&mut d);
            d.Usage = D3D11_USAGE_STAGING; d.BindFlags = 0; d.MiscFlags = 0; d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut t = None; self.dev.CreateTexture2D(&d, None, Some(&mut t)).ok()?; let t = t?;
            self.ctx.CopyResource(&t, src);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default(); self.ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m)).ok()?;
            let mut px = Vec::with_capacity((d.Width * d.Height * 4) as usize);
            for y in 0..d.Height { let r = std::slice::from_raw_parts((m.pData as *const u8).add((y * m.RowPitch) as usize), d.Width as usize * 4); for c in r.chunks_exact(4) { px.extend([c[2], c[1], c[0], 255]) } }
            self.ctx.Unmap(&t, 0);
            Some(Image { w: d.Width, h: d.Height, px })
        }
    }
}
impl Drop for Gfx {
    fn drop(&mut self) { unsafe { self.ctx.ClearState(); self.ctx.Flush(); if !self.wait.is_invalid() && self.wait.0 as usize != 0 { let _ = CloseHandle(self.wait); } } }
}
