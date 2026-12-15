//! Same opaque rotating cube on the CPU and VirGL. Sort faces back to
//! front because this minimal device pass has no depth attachment.
use alloc::boxed::Box;
use yarixos_app::render_queue::RenderQueue;
use yarixos_gfx::{
    Accelerator, BlitMode, Canvas, Color, Point, Size, Surface,
    game::{Renderer, Vertex},
};

struct Scene {
    device: Option<Accelerator>,
    cpu: Renderer,
}
impl Scene {
    fn new(software: bool) -> Self {
        Self {
            device: if software {
                None
            } else {
                yarixos_app::accelerator()
            },
            cpu: Renderer::new(0, 0),
        }
    }
    fn draw(
        &mut self,
        (mut image, size, angle): (Surface<'static>, Size, f32),
    ) -> (Surface<'static>, bool) {
        if image.size() != size {
            image = Surface::new(size.w, size.h);
        }
        let corners = core::array::from_fn::<_, 8, _>(|i| {
            let axis = |m: usize| if i & m == 0 { -1. } else { 1. };
            let mut v = Vertex {
                position: [axis(1), axis(2), axis(4)],
                uv: [0., 0.],
            }
            .rotated(angle, angle * 0.57);
            v.position[2] += 3.;
            v
        });
        let mut faces = [
            ([0, 1, 3, 2], 0xff38d4bd),
            ([4, 5, 7, 6], 0xffffb244),
            ([0, 2, 6, 4], 0xff618dff),
            ([1, 3, 7, 5], 0xfffc6576),
            ([0, 1, 5, 4], 0xffb084fd),
            ([2, 3, 7, 6], 0xff5ee6ff),
        ];
        let depth =
            |face: &([usize; 4], u32)| face.0.iter().map(|&i| corners[i].position[2]).sum::<f32>();
        faces.sort_unstable_by(|a, b| depth(b).total_cmp(&depth(a)));
        if let Some(device) = &mut self.device {
            let mut vertices = [[0.; 8]; 36];
            for (part, (face, c)) in vertices.chunks_exact_mut(6).zip(faces) {
                let [r, g, b, _] = Color(c).to_rgba().map(|v| v as f32 / 255.);
                for (out, index) in part.iter_mut().zip([0, 1, 2, 0, 2, 3]) {
                    let [x, y, z] = corners[face[index]].position;
                    *out = [x * size.h as f32 / size.w as f32, -y, 0., z, r, g, b, 1.];
                }
            }
            if device.triangles(&vertices, &mut image) {
                return (image, true);
            }
        }
        if self.cpu.view().bounds().size() != size {
            self.cpu = Renderer::new(size.w, size.h);
        }
        self.cpu.begin(Color::BLACK);
        for (face, color) in faces {
            self.cpu.draw(
                &face.map(|i| corners[i]),
                &[[0, 1, 2], [0, 2, 3]],
                Color(color),
                None,
            );
        }
        image
            .pixels_mut()
            .copy_from_slice(self.cpu.color_target().pixels());
        (image, false)
    }
}

pub fn scene(
    software: bool,
    asynchronous: bool,
    bench: bool,
) -> yarixos_rt::Result<Box<dyn FnMut(&mut Canvas, f32)>> {
    let mut sync = Scene::new(software);
    let mut queue = if asynchronous {
        let mut worker = Scene::new(software);
        Some(RenderQueue::new(move |input| worker.draw(input))?)
    } else {
        None
    };
    let mut back = Surface::new(0, 0);
    let mut reported = None;
    Ok(Box::new(move |canvas, angle| {
        let size = canvas.bounds().size();
        let next = core::mem::replace(&mut back, Surface::new(0, 0));
        let (image, used) = if let Some(q) = &mut queue {
            let previous = q.collect(true);
            // Present the completed frame while the worker renders the next.
            if q.submit((next, size, angle)).is_err() {
                return;
            }
            match previous {
                Some((frame, used)) if frame.size() == size => (frame, used),
                _ => sync.draw((Surface::new(size.w, size.h), size, angle)),
            }
        } else {
            sync.draw((next, size, angle))
        };
        if bench && reported != Some(used) {
            yarixos_rt::println!(
                "game3d: triangles {} {}",
                if used { "VirGL" } else { "CPU" },
                if asynchronous { "async" } else { "sync" }
            );
            reported = Some(used);
        }
        canvas.blit(&image.view(), image.bounds(), Point::ZERO, BlitMode::Copy);
        back = image;
    }))
}
