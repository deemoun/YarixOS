#[path = "../src/levels.rs"]
mod levels;

#[test]
fn routes_are_walkable_including_the_return_leg() {
    for level in &levels::LEVELS {
        assert!(level.pass(1.8, 3.5));
        assert!(level.rows.iter().all(|r| r.len() == level.rows[0].len()));
        let mut visited = std::collections::HashSet::new();
        let mut stack = vec![(1, 3)];
        while let Some((x, y)) = stack.pop() {
            if level.tile(x, y) == b'.' && visited.insert((x, y)) {
                stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
            }
        }
        for route in level.routes {
            assert!(route.len() >= 2);
            for i in 0..route.len() {
                let (x, y) = route[i];
                assert!(visited.contains(&(x as i32, y as i32)));
                let (a, b) = route[(i + 1) % route.len()];
                assert!(x == a || y == b);
                let steps = ((a - x).abs().max((b - y).abs()) * 10.).ceil() as usize;
                for j in 0..=steps {
                    let t = j as f32 / steps as f32;
                    assert!(
                        level.pass(x + (a - x) * t, y + (b - y) * t),
                        "{} {x} {y} -> {a} {b}",
                        level.title
                    );
                }
            }
        }
    }
    assert!(levels::LEVELS.iter().any(|l| l.blocks));
}
