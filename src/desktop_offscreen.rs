//! Optional visual-QA helper: real egui-wgpu pixels without a native window.
//! No application state, OS capture or extra dependency is involved.
use eframe::{egui, egui_wgpu, wgpu};
use std::{
    future::Future,
    path::Path,
    sync::{mpsc, Arc},
    task::{Context, Poll, Wake, Waker},
    thread,
    time::{Duration, Instant},
};

fn wait<F: Future>(future: F) -> Result<F::Output, String> {
    struct Signal(thread::Thread);
    impl Wake for Signal {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Signal(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    let start = Instant::now();
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return Ok(value),
            Poll::Pending => {
                if start.elapsed() > Duration::from_secs(30) {
                    return Err("Offscreen graphics initialization timed out".into());
                }
                thread::park_timeout(Duration::from_millis(20));
            }
        }
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}
fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}
fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), width as usize * height as usize * 4);
    let mut rows = Vec::with_capacity(rgba.len() + height as usize);
    for row in rgba.chunks_exact(width as usize * 4) {
        rows.push(0);
        rows.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut pieces = rows.chunks(65535).peekable();
    while let Some(piece) = pieces.next() {
        z.push(u8::from(pieces.peek().is_none()));
        let len = piece.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(piece);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &rows {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Upload all frame texture deltas, paint the final real egui frame, and save PNG.
/// Pass every FullOutput since creating `ctx`; the last one determines the scene.
/// `size` is in physical pixels, matching final pixels_per_point and screen rect.
pub fn capture(
    ctx: &egui::Context,
    frames: &[egui::FullOutput],
    size: [u32; 2],
    path: &Path,
) -> Result<serde_json::Value, String> {
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("Existing capture kept; choose a new output path".into());
    }
    let last = frames.last().ok_or("No egui frames supplied")?;
    let [width, height] = size;
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("Capture dimensions must be 1..8192 pixels".into());
    }
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapter = wait(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))?
    .ok_or("No offscreen graphics adapter available")?;
    let info = adapter.get_info();
    let (device, queue) = wait(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("Note Lab visual QA"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
        },
        None,
    ))?
    .map_err(|e| e.to_string())?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Note Lab offscreen image"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);
    for (i, frame) in frames.iter().enumerate() {
        for (id, delta) in &frame.textures_delta.set {
            renderer.update_texture(&device, &queue, *id, delta);
        }
        if i + 1 < frames.len() {
            for id in &frame.textures_delta.free {
                renderer.free_texture(id);
            }
        }
    }
    let jobs = ctx.tessellate(last.shapes.clone(), last.pixels_per_point);
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: size,
        pixels_per_point: last.pixels_per_point,
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("Note Lab offscreen capture"),
    });
    let callbacks = renderer.update_buffers(&device, &queue, &mut encoder, &jobs, &screen);
    let view = target.create_view(&Default::default());
    {
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Note Lab UI paint"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            })
            .forget_lifetime();
        renderer.render(&mut pass, &jobs, &screen);
    }
    let stride = (width * 4 + 255) & !255;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Note Lab pixels"),
        size: u64::from(stride) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        target.size(),
    );
    queue.submit(
        callbacks
            .into_iter()
            .chain(std::iter::once(encoder.finish())),
    );
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    let _ = device.poll(wgpu::Maintain::Wait);
    rx.recv_timeout(Duration::from_secs(15))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let mapped = buffer.slice(..).get_mapped_range();
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for row in mapped.chunks_exact(stride as usize) {
        rgba.extend_from_slice(&row[..width as usize * 4]);
    }
    drop(mapped);
    buffer.unmap();
    let bytes = png(width, height, &rgba);
    use std::io::Write;
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    output.write_all(&bytes).map_err(|e| e.to_string())?;
    Ok(
        serde_json::json!({"path":path,"width":width,"height":height,"pixels_per_point":last.pixels_per_point,"frames":frames.len(),"adapter":info.name,"backend":format!("{:?}",info.backend),"format":"Rgba8Unorm","renderer":"egui-wgpu 0.31.1","png_bytes":bytes.len(),"scope":"Offscreen real egui paint, no native window/title-bar/events/VoiceOver verification"}),
    )
}
