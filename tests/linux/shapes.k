// used by core.k
enum Shape { Dot, Circle(f64), Rect { w: f64, h: f64 } }
fn area(s: Shape) -> f64 { match s { Shape::Dot => 0.0, Shape::Circle(r) => r * r * 3.0, Shape::Rect { w, h } => w * h } }
