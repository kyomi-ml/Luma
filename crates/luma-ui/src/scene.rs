//! One uniform upload per visible surface. Shader compilation runs away from
//! the window procedure. A high contrast fallback can draw the first frame.
use bytemuck::{Pod, Zeroable};
use eframe::{
    egui::{self, Painter, Rect},
    egui_wgpu,
};
use std::sync::{Arc, OnceLock};

/// Keep the driver's upload heaps small. Initializing both Direct3D and
/// Vulkan on multi-adapter systems can itself cost more than the UI.
pub fn renderer() -> egui_wgpu::WgpuConfiguration {
    // There is no benefit in queuing several frames of the same view.
    // Backends clamp this hint to the presentation modes they support.
    let mut config = egui_wgpu::WgpuConfiguration {
        desired_maximum_frame_latency: Some(1),
        ..Default::default()
    };
    let mut setup = egui_wgpu::WgpuSetupCreateNew::default();
    let descriptor = setup.device_descriptor;
    setup.device_descriptor = Arc::new(move |adapter| {
        let mut desc = descriptor(adapter);
        desc.memory_hints = wgpu::MemoryHints::MemoryUsage;
        desc
    });
    if setup
        .instance_descriptor
        .backends
        .contains(wgpu::Backends::VULKAN)
    {
        let mut vk = setup.instance_descriptor.clone();
        vk.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(&vk);
        let request = wgpu::RequestAdapterOptions {
            power_preference: setup.power_preference,
            ..Default::default()
        };
        if let Ok(adapter) = pollster::block_on(instance.request_adapter(&request))
            && adapter.get_info().device_type != wgpu::DeviceType::Cpu
            && let Ok((device, queue)) =
                pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
        {
            config.wgpu_setup = egui_wgpu::WgpuSetupExisting {
                instance,
                adapter,
                device,
                queue,
            }
            .into();
            return config;
        }
    }
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    #[cfg(feature = "qa")]
    if std::env::var("LUMA_QA_SOFTWARE").as_deref() == Ok("1") {
        setup.native_adapter_selector = Some(Arc::new(|adapters, surface| {
            adapters
                .iter()
                .find(|adapter| {
                    adapter.get_info().device_type == wgpu::DeviceType::Cpu
                        && surface.is_none_or(|s| adapter.is_surface_supported(s))
                })
                .cloned()
                .ok_or_else(|| "No software adapter supports the test window".to_owned())
        }));
    }
    config.wgpu_setup = setup.into();
    config
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Scene {
    pub viewport: [f32; 4],
    pub pointer: [f32; 4],
    pub rail: [f32; 4],
    pub dock: [f32; 4],
    pub tab: [f32; 4],
    pub search: [f32; 4],
    pub menu: [f32; 4],
    pub tone: [f32; 4],
    pub wave: [f32; 4],
}
pub fn lens(rect: Rect) -> [f32; 4] {
    if !rect.is_positive() || !rect.is_finite() {
        return [0.; 4];
    }
    [
        rect.center().x,
        rect.center().y,
        rect.width() * 0.5,
        rect.height() * 0.5,
    ]
}

#[derive(Default, Clone)]
pub struct Graphics(Arc<OnceLock<Arc<Programs>>>, bool);
impl Graphics {
    pub fn ready(&self) -> bool {
        self.0.get().is_some()
    }
    pub fn software(&self) -> bool {
        self.1
    }
    pub fn warm(cc: &eframe::CreationContext<'_>) -> Self {
        let mut service = Self::default();
        if let Some(state) = &cc.wgpu_render_state {
            // WARP is useful on remote sessions and Windows VMs. The CPU
            // fallback avoids running the full-screen optical shader in software.
            if state.adapter.get_info().device_type == wgpu::DeviceType::Cpu {
                service.1 = true;
                return service;
            }
            let device = state.device.clone();
            let format = state.target_format;
            let ready = service.0.clone();
            let ctx = cc.egui_ctx.clone();
            let _ = std::thread::Builder::new()
                .name("luma-graphics".into())
                .spawn(move || {
                    let shaders = Programs::new(&device, format);
                    let _ = ready.set(Arc::new(shaders));
                    ctx.request_repaint();
                });
        }
        service
    }
    pub fn paint(&self, painter: &Painter, rect: Rect, hero: bool, scene: Scene) -> bool {
        if !painter.clip_rect().intersects(rect) || !rect.is_positive() {
            return false;
        }
        let Some(programs) = self.0.get() else {
            return false;
        };
        painter.add(egui_wgpu::Callback::new_paint_callback(
            rect,
            Callback {
                scene,
                hero,
                programs: programs.clone(),
                menu: (!hero).then(|| {
                    let slot = MenuSlot::default();
                    painter
                        .ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("menu-lens"), slot.clone()));
                    slot
                }),
            },
        ));
        true
    }
}

struct Uniform {
    group: wgpu::BindGroup,
    buf: wgpu::Buffer,
}
impl Uniform {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Scene parameters"),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            size: std::mem::size_of::<Scene>() as u64,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Scene"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buf.as_entire_binding(),
            }],
        });
        Self { group, buf }
    }
}
struct Programs {
    fabric: wgpu::RenderPipeline,
    eclipse: wgpu::RenderPipeline,
    ribbon: wgpu::RenderPipeline,
    window: Uniform,
    hero: Uniform,
}
impl Programs {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Scene layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let build = |vs: &str, fs: &str, topology: wgpu::PrimitiveTopology| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pipeline),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        Self {
            fabric: build("vertex", "fabric", wgpu::PrimitiveTopology::TriangleList),
            eclipse: build("vertex", "eclipse", wgpu::PrimitiveTopology::TriangleList),
            ribbon: build(
                "ribbon",
                "thread_color",
                wgpu::PrimitiveTopology::TriangleStrip,
            ),
            window: Uniform::new(device, &layout),
            hero: Uniform::new(device, &layout),
        }
    }
}

// The menu lays out after the background but before wgpu prepares the frame.
// A fresh slot per paint keeps the optical edge in sync even on rapid reversals.
type MenuSlot = Arc<OnceLock<[f32; 4]>>;
pub(crate) fn present_menu(ctx: &egui::Context, r: Rect) {
    if let Some(slot) = ctx.data(|d| d.get_temp::<MenuSlot>(egui::Id::new("menu-lens"))) {
        let _ = slot.set(lens(r));
    }
}

struct Callback {
    menu: Option<MenuSlot>,
    programs: Arc<Programs>,
    scene: Scene,
    hero: bool,
}
impl egui_wgpu::CallbackTrait for Callback {
    fn prepare(
        &self,
        _: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        _: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let surface = if self.hero {
            &self.programs.hero
        } else {
            &self.programs.window
        };
        let mut scene = self.scene;
        // Use the DPI of this render pass, including the first frame after a
        // monitor transition. The vector contours use the same physical pixel.
        scene.viewport[3] = screen.pixels_per_point;
        if let Some(rect) = self.menu.as_ref().and_then(|slot| slot.get()) {
            scene.menu = *rect;
        }
        queue.write_buffer(&surface.buf, 0, bytemuck::bytes_of(&scene));
        Vec::new()
    }
    fn paint(
        &self,
        _: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _: &egui_wgpu::CallbackResources,
    ) {
        let programs = &self.programs;
        if self.hero {
            pass.set_pipeline(&programs.eclipse);
            pass.set_bind_group(0, &programs.hero.group, &[]);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&programs.ribbon);
            pass.draw(0..112 * 262, 0..1);
        } else {
            pass.set_pipeline(&programs.fabric);
            pass.set_bind_group(0, &programs.window.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn validate_shaders() {
        let text = include_str!("scene.wgsl");
        let module = naga::front::wgsl::parse_str(text)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(text)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
