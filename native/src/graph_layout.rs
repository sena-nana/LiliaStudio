//! 图谱的确定性力导向布局：同一份数据每次打开位置一致。

const ITERATIONS: usize = 160;
/// 向心力，避免没有关联的对象飘到画布边缘。
const GRAVITY: f32 = 1.0;
const SPACING: f32 = 130.0;
/// 节点是横向的长条，横向多留一些距离。
const STRETCH: f32 = 1.7;

pub fn layout(count: usize, edges: &[(usize, usize)]) -> Vec<(f32, f32)> {
    // 黄金角螺旋作起点，避免初始重叠也不需要随机数。
    let mut points: Vec<(f32, f32)> = (0..count)
        .map(|index| {
            let radius = SPACING * 0.6 * (index as f32).sqrt();
            let angle = index as f32 * 2.399_963;
            (radius * angle.cos(), radius * angle.sin())
        })
        .collect();
    for step in 0..ITERATIONS {
        let limit = SPACING * 0.5 * (1.0 - step as f32 / ITERATIONS as f32);
        let mut forces = vec![(0.0_f32, 0.0_f32); count];
        for a in 0..count {
            for b in (a + 1)..count {
                let (dx, dy) = (points[a].0 - points[b].0, points[a].1 - points[b].1);
                let distance_squared = (dx * dx + dy * dy).max(1.0);
                let push = SPACING * SPACING / distance_squared;
                forces[a].0 += dx * push;
                forces[a].1 += dy * push;
                forces[b].0 -= dx * push;
                forces[b].1 -= dy * push;
            }
        }
        for &(a, b) in edges {
            let (dx, dy) = (points[a].0 - points[b].0, points[a].1 - points[b].1);
            let pull = (dx * dx + dy * dy).sqrt() / SPACING;
            forces[a].0 -= dx * pull;
            forces[a].1 -= dy * pull;
            forces[b].0 += dx * pull;
            forces[b].1 += dy * pull;
        }
        for (point, force) in points.iter_mut().zip(forces) {
            let (fx, fy) = (force.0 - point.0 * GRAVITY, force.1 - point.1 * GRAVITY);
            let length = (fx * fx + fy * fy).sqrt().max(0.001);
            let scale = length.min(limit) / length;
            point.0 += fx * scale;
            point.1 += fy * scale;
        }
    }
    for point in &mut points {
        point.0 *= STRETCH;
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
        ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
    }

    #[test]
    fn connected_nodes_end_up_closer_and_nothing_overlaps() {
        let points = layout(12, &[(0, 11), (0, 1), (2, 3)]);
        let mut total = 0.0;
        for a in 0..12 {
            for b in (a + 1)..12 {
                assert!(distance(points[a], points[b]) > 60.0, "{a} 与 {b} 重叠");
                total += distance(points[a], points[b]);
            }
        }
        assert!(distance(points[0], points[11]) < total / 66.0);
        assert_eq!(points, layout(12, &[(0, 11), (0, 1), (2, 3)]));
    }
}
