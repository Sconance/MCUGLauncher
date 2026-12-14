//! MCUGLauncher 宿主内置的 `liquid-rust` WebGPU (WASM) 运行时。
//!
//! 由宿主通过 `mcugl-host://liquid-glass/` 统一分发，供官方前端与第三方前端包
//! 通过 `@mcugl/frontpack-sdk` 直接驱动 GPU 加速的液态玻璃渲染。
#![cfg(target_arch = "wasm32")]

use liquid_rust::{
    Color, ContainerId, Frame, Glass, GlassId, Material, Rect, Renderer, Scene, Shape, Spring, Vec2,
};
use wasm_bindgen::prelude::*;

/// 渲染在 `<canvas>` 上的 `liquid-rust` 液态玻璃场景句柄。
#[wasm_bindgen]
pub struct LiquidGlass {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    renderer: Renderer,
    content: wgpu::Texture,
    content_changed: bool,
    scene: Scene,
    glass: Vec<GlassId>,
    containers: Vec<ContainerId>,
    scale: f32,
}

#[wasm_bindgen]
impl LiquidGlass {
    /// 基于 WebGPU `<canvas>` 与背景 `ImageBitmap` 创建液态玻璃渲染器。
    /// `canvas` 尺寸应为设备像素，`scale` 为 `devicePixelRatio`。
    pub async fn create(
        canvas: web_sys::HtmlCanvasElement,
        background: web_sys::ImageBitmap,
        scale: f32,
    ) -> Result<LiquidGlass, JsValue> {
        let width = canvas.width().max(1);
        let height = canvas.height().max(1);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(|e| JsValue::from_str(&e.to_string()))?;

        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or_else(|| JsValue::from_str("canvas surface configuration not supported"))?;
        let view_format = config.format.add_srgb_suffix();
        config.view_formats = vec![view_format];
        config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
        surface.configure(&device, &config);

        let content = create_content_texture(&device, width, height);
        upload_bitmap(&queue, &content, &background, width, height);

        Ok(LiquidGlass {
            renderer: Renderer::new(&device, view_format),
            surface,
            device,
            queue,
            config,
            view_format,
            content,
            content_changed: true,
            scene: Scene::new(),
            glass: Vec::new(),
            containers: Vec::new(),
            scale: scale.max(0.5),
        })
    }

    /// 窗口尺寸或 DPR 变化时重新配置表面与内容纹理，可选同时更新背景图。
    pub fn resize(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
        background: Option<web_sys::ImageBitmap>,
    ) {
        let width = width.max(1);
        let height = height.max(1);
        self.scale = scale.max(0.5);
        if self.config.width != width || self.config.height != height {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
            self.content = create_content_texture(&self.device, width, height);
            self.content_changed = true;
        }
        if let Some(bg) = background {
            upload_bitmap(&self.queue, &self.content, &bg, width, height);
            self.content_changed = true;
        }
    }

    /// 更新背景内容纹理（例如切换壁纸或背景内容变化时）。
    #[wasm_bindgen(js_name = updateContent)]
    pub fn update_content(&mut self, background: web_sys::ImageBitmap) {
        upload_bitmap(
            &self.queue,
            &self.content,
            &background,
            self.config.width,
            self.config.height,
        );
        self.content_changed = true;
    }

    /// 新建玻璃融合容器（`GlassEffectContainer`），返回容器句柄。
    #[wasm_bindgen(js_name = addContainer)]
    pub fn add_container(&mut self, spacing: f32, z: i32) -> u32 {
        self.containers.push(self.scene.add_container(spacing, z));
        self.containers.len() as u32 - 1
    }

    /// 修改容器的液态融合距离（CSS 像素）；设为 0 关闭融合。
    #[wasm_bindgen(js_name = setContainerSpacing)]
    pub fn set_container_spacing(&mut self, container: u32, spacing: f32) {
        if let Some(&c) = self.containers.get(container as usize) {
            self.scene.set_container_spacing(c, spacing);
        }
    }

    /// 开关弹簧物理系统（`false` 时所有变化立即落位）。
    #[wasm_bindgen(js_name = setPhysics)]
    pub fn set_physics(&mut self, on: bool) {
        self.scene.physics = on;
    }

    /// 控制高层玻璃是否折射下层玻璃（`false` 时每层只折射背景）。
    #[wasm_bindgen(js_name = setGlassOnGlass)]
    pub fn set_glass_on_glass(&mut self, on: bool) {
        self.scene.glass_on_glass = on;
    }

    /// 添加一块玻璃（坐标为 CSS 像素）。
    /// `material`: `"regular"` | `"clear"` | `"clear-bar"` | `"tinted"` | `"identity"`；
    /// `radius < 0` 表示胶囊形；`container < 0` 表示不属于任何容器。
    #[expect(clippy::too_many_arguments, reason = "flat JS binding")]
    pub fn add(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        material: &str,
        tint: u32,
        interactive: bool,
        lens: bool,
        container: i32,
        z: i32,
    ) -> u32 {
        let mut glass = base_glass(x, y, w, h, radius, material, tint).z(z);
        if interactive {
            glass = glass.interactive();
        }
        if lens {
            glass = glass.lens();
        }
        if let Some(&c) = usize::try_from(container)
            .ok()
            .and_then(|c| self.containers.get(c))
        {
            glass = glass.container(c);
        }
        self.glass.push(self.scene.add(glass));
        self.glass.len() as u32 - 1
    }

    /// 从已有玻璃 `source` 中生长出新玻璃（带液态颈融合过渡）。
    #[wasm_bindgen(js_name = expandFrom)]
    #[expect(clippy::too_many_arguments, reason = "flat JS binding")]
    pub fn expand_from(
        &mut self,
        source: u32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        material: &str,
        tint: u32,
    ) -> u32 {
        let glass = base_glass(x, y, w, h, radius, material, tint);
        let id = match self.glass.get(source as usize) {
            Some(&from) => self.scene.expand_from(from, glass, Spring::new(0.5, 0.2)),
            None => self.scene.add(glass),
        };
        self.glass.push(id);
        self.glass.len() as u32 - 1
    }

    /// 将玻璃 `id` 收缩回 `target` 并消散。
    #[wasm_bindgen(js_name = collapseInto)]
    pub fn collapse_into(&mut self, id: u32, target: u32) {
        if let (Some(&id), Some(&target)) =
            (self.glass.get(id as usize), self.glass.get(target as usize))
        {
            self.scene.collapse_into(id, target, Spring::new(0.35, 0.0));
        }
    }

    /// 从 `source` 以弹出弹簧（`Spring::EMERGE`）形变出新玻璃（无液态颈）。
    #[wasm_bindgen(js_name = morphFrom)]
    #[expect(clippy::too_many_arguments, reason = "flat JS binding")]
    pub fn morph_from(
        &mut self,
        source: u32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        material: &str,
        tint: u32,
        z: i32,
    ) -> u32 {
        let glass = base_glass(x, y, w, h, radius, material, tint).z(z);
        let id = match self.glass.get(source as usize) {
            Some(&from) => self.scene.morph_from(from, glass, Spring::EMERGE),
            None => self.scene.add(glass),
        };
        self.glass.push(id);
        self.glass.len() as u32 - 1
    }

    /// 将玻璃 `id` 以退回弹簧（`Spring::RECEDE`）缩回 `target` 并销毁。
    #[wasm_bindgen(js_name = shrinkInto)]
    pub fn shrink_into(&mut self, id: u32, target: u32) {
        if let (Some(&id), Some(&target)) =
            (self.glass.get(id as usize), self.glass.get(target as usize))
        {
            self.scene.shrink_into(id, target, Spring::RECEDE);
        }
    }

    /// 用弹簧动画将玻璃 `id` 移动到新位置/尺寸（CSS 像素）。
    #[wasm_bindgen(js_name = setFrame)]
    pub fn set_frame(&mut self, id: u32, x: f32, y: f32, w: f32, h: f32) {
        if let Some(&id) = self.glass.get(id as usize) {
            self.scene.set_frame(id, Rect::new(x, y, w, h));
        }
    }

    /// 无弹簧动画，立即落位（适用于窗口 resize 等布局同步）。
    pub fn place(&mut self, id: u32, x: f32, y: f32, w: f32, h: f32) {
        if let Some(&id) = self.glass.get(id as usize) {
            self.scene.place(id, Rect::new(x, y, w, h));
        }
    }

    /// 切换玻璃材质（`duration > 0` 时平滑过渡，否则瞬间生效）。
    #[wasm_bindgen(js_name = setMaterial)]
    pub fn set_material(&mut self, id: u32, material: &str, tint: u32, duration: f32) {
        if let Some(&id) = self.glass.get(id as usize) {
            let mat = parse_material(material, tint);
            if duration > 0.0 {
                self.scene
                    .set_material_with(id, mat, Spring::new(duration, 0.0));
            } else {
                self.scene.set_material(id, mat);
            }
        }
    }

    /// 消散并移除玻璃 `id`。
    pub fn remove(&mut self, id: u32) {
        if let Some(&id) = self.glass.get(id as usize) {
            self.scene.remove(id);
        }
    }

    /// 清空场景中的所有玻璃与容器（保留外观与内容纹理）。
    pub fn clear(&mut self) {
        let appearance = self.scene.appearance;
        let physics = self.scene.physics;
        let glass_on_glass = self.scene.glass_on_glass;
        self.scene = Scene::new();
        self.scene.appearance = appearance;
        self.scene.physics = physics;
        self.scene.glass_on_glass = glass_on_glass;
        self.glass.clear();
        self.containers.clear();
    }

    /// 指针按下（CSS 像素）；返回命中的玻璃句柄或 -1。
    #[wasm_bindgen(js_name = pointerDown)]
    pub fn pointer_down(&mut self, x: f32, y: f32) -> i32 {
        let hit = self.scene.pointer_down(Vec2::new(x, y));
        hit.and_then(|id| self.glass.iter().position(|&g| g == id))
            .map_or(-1, |i| i as i32)
    }

    /// 指针移动（CSS 像素）。
    #[wasm_bindgen(js_name = pointerMove)]
    pub fn pointer_move(&mut self, x: f32, y: f32) {
        self.scene.pointer_move(Vec2::new(x, y));
    }

    /// 指针抬起。
    #[wasm_bindgen(js_name = pointerUp)]
    pub fn pointer_up(&mut self) {
        self.scene.pointer_up();
    }

    /// 设置外观参数：透明度滑块（0..1）、深色模式、无障碍选项与小组件自适应。
    #[wasm_bindgen(js_name = setAppearance)]
    pub fn set_appearance(
        &mut self,
        transparency: f32,
        dark: bool,
        reduce_transparency: bool,
        increase_contrast: bool,
        reduce_motion: bool,
        adapt_to_content: bool,
    ) {
        let a = &mut self.scene.appearance;
        a.transparency = transparency;
        a.dark = dark;
        a.reduce_transparency = reduce_transparency;
        a.increase_contrast = increase_contrast;
        a.reduce_motion = reduce_motion;
        a.adapt_to_content = adapt_to_content;
    }

    /// 设置高光入射角度（度，0 为正上方，顺时针）。
    #[wasm_bindgen(js_name = setLightAngle)]
    pub fn set_light_angle(&mut self, degrees: f32) {
        self.scene.set_light_angle(degrees);
    }

    /// 推进 `dt` 秒并渲染一帧。返回 `true` 表示仍在动画中，需要继续请求下一帧。
    pub fn frame(&mut self, dt: f32) -> bool {
        let animating = self.scene.update(dt);
        let surface_texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            _ => return animating,
        };
        let target = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.view_format),
                ..Default::default()
            });
        let content = self.content.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let frame = Frame {
            content: &content,
            target: &target,
            size: (self.config.width, self.config.height),
            scale: self.scale,
            content_changed: self.content_changed,
        };
        self.renderer
            .render(&self.device, &self.queue, &mut encoder, &frame, &self.scene);
        self.queue.submit([encoder.finish()]);
        self.queue.present(surface_texture);
        self.content_changed = false;
        animating
    }
}

fn create_content_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mcugl-liquid-glass-content"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

fn upload_bitmap(
    queue: &wgpu::Queue,
    content: &wgpu::Texture,
    background: &web_sys::ImageBitmap,
    width: u32,
    height: u32,
) {
    let copy_w = background.width().min(width);
    let copy_h = background.height().min(height);
    if copy_w == 0 || copy_h == 0 {
        return;
    }
    queue.copy_external_image_to_texture(
        &wgpu::CopyExternalImageSourceInfo {
            source: wgpu::ExternalImageSource::ImageBitmap(background.clone()),
            origin: wgpu::Origin2d::ZERO,
            flip_y: false,
        },
        wgpu::CopyExternalImageDestInfo {
            texture: content,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
            color_space: wgpu::PredefinedColorSpace::Srgb,
            premultiplied_alpha: false,
        },
        wgpu::Extent3d {
            width: copy_w,
            height: copy_h,
            depth_or_array_layers: 1,
        },
    );
}

fn parse_material(material: &str, tint: u32) -> Material {
    match material {
        "clear" => Material::clear(),
        "clear-bar" => Material::clear_bar(),
        "tinted" => Material::tinted(Color::hex(tint)),
        "identity" => Material::identity(),
        _ => Material::regular(),
    }
}

fn base_glass(x: f32, y: f32, w: f32, h: f32, radius: f32, material: &str, tint: u32) -> Glass {
    let shape = if radius < 0.0 {
        Shape::Capsule
    } else {
        Shape::Rounded(radius)
    };
    Glass::new(Rect::new(x, y, w, h))
        .shape(shape)
        .material(parse_material(material, tint))
}
