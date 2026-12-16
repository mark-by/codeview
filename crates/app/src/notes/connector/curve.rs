use gpui_kit::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, fill, point, px, size};

#[derive(Clone, Copy)]
pub(super) struct Curve(pub(super) [Point<Pixels>; 2]);

impl Curve {
    // У обеих контрольных точек x находится посередине, а y совпадает с ближайшим концом.
    fn at(self, t: f32) -> Point<Pixels> {
        let Self([start, end]) = self;
        let delta = end.relative_to(&start);
        let x = t * t.mul_add(t - 1.5, 1.5);
        let y = t * t * t.mul_add(-2., 3.);
        super::interpolate(start, delta, point(x, y))
    }

    pub(super) fn contains(self, position: Point<Pixels>) -> bool {
        let Self([start, end]) = self;
        let radius = 6.;
        // Обе координаты монотонны. Ищем пересечение с квадратом вокруг указателя.
        let mut low = 0.;
        let mut high = 1.;
        for _ in 0..14 {
            let t = f32::midpoint(low, high);
            let p = self.at(t);
            let delta = position.relative_to(&p).map(f32::from);
            let dx = if start.x < end.x { delta.x } else { -delta.x };
            let dy = if start.y < end.y { delta.y } else { -delta.y };
            if dx > radius || dy > radius {
                low = t;
            } else if dx < -radius || dy < -radius {
                high = t;
            } else {
                return true;
            }
        }
        false
    }

    pub(super) fn paint(self, (pinned, ink): (bool, Hsla), window: &mut Window) {
        let Self([start, end]) = self;
        if pinned {
            let mid = px(f32::midpoint(start.x.into(), end.x.into()));
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(start);
            path.cubic_bezier_to(end, point(mid, start.y), point(mid, end.y));
            match path.build() {
                Ok(path) => window.paint_path(path, ink),
                Err(error) => tracing::warn!(%error, "не удалось нарисовать связь заметки"),
            }
        } else {
            self.dotted(ink, window);
        }
        for end in [start, end] {
            dot((end, px(4.)), ink, window);
        }
    }

    fn dotted(self, ink: Hsla, window: &mut Window) {
        let Self([mut previous, _]) = self;
        let period = 8.;
        let mut remaining = px(period);
        // Переносим остаток шага между отрезками, чтобы точки не сгущались у концов.
        for i in 1..=64_u16 {
            let next = self.at(f32::from(i) / 64.);
            let delta = next.relative_to(&previous);
            let length = px(f32::from(delta.x).hypot(f32::from(delta.y)));
            while remaining <= length {
                let ratio = f32::from(remaining) / f32::from(length);
                let center = super::interpolate(previous, delta, point(ratio, ratio));
                dot((center, px(1.35)), ink, window);
                remaining = px(f32::from(remaining) + period);
            }
            remaining = px(f32::from(remaining) - f32::from(length));
            previous = next;
        }
    }
}

fn dot((center, radius): (Point<Pixels>, Pixels), ink: Hsla, window: &mut Window) {
    let diameter = px(f32::from(radius) * 2.);
    let bounds = Bounds::centered_at(center, size(diameter, diameter));
    window.paint_quad(fill(bounds, ink).corner_radii(radius));
}

#[cfg(test)]
mod tests {
    use super::{Curve, point, px};

    #[test]
    fn hit_follows_the_bend_not_the_chord() {
        let curve = Curve([point(px(320.), px(0.)), point(px(0.), px(320.))]);
        assert!(curve.contains(point(px(225.), px(50.))));
        assert!(!curve.contains(point(px(240.), px(80.))));
    }
}
