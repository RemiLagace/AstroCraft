//! Recherche rapide des points les plus proches, dans le plan.

pub type Point = [f64; 2];

/// Arbre k-d implicite : le milieu de chaque tranche la sépare en deux.
pub struct Tree<'a> {
    points: &'a [Point],
    order: Vec<u32>,
}

impl<'a> Tree<'a> {
    pub fn new(points: &'a [Point]) -> Tree<'a> {
        fn split(points: &[Point], order: &mut [u32], axis: usize) {
            if order.len() > 1 {
                let middle = order.len() / 2;
                order.select_nth_unstable_by(middle, |&a, &b| points[a as usize][axis].total_cmp(&points[b as usize][axis]));
                let (low, high) = order.split_at_mut(middle);
                split(points, low, 1 - axis);
                split(points, &mut high[1..], 1 - axis);
            }
        }
        let mut order: Vec<u32> = (0..points.len() as u32).collect();
        split(points, &mut order, 0);
        Tree { points, order }
    }

    /// Les `k` points les plus proches à moins de `radius` : (distance, rang), du plus près au plus loin.
    pub fn near(&self, p: Point, k: usize, radius: f64) -> Vec<(f64, usize)> {
        let mut best = Vec::with_capacity(k.saturating_add(1).min(16));
        let mut limit = radius * radius;
        if k > 0 && p.iter().all(|v| v.is_finite()) {
            self.look(&self.order, 0, p, k, &mut limit, &mut best);
        }
        best.into_iter().map(|(d, i): (f64, usize)| (d.sqrt(), i)).collect()
    }

    pub fn nearest(&self, p: Point, radius: f64) -> Option<(f64, usize)> {
        self.near(p, 1, radius).first().copied()
    }

    fn look(&self, order: &[u32], axis: usize, p: Point, k: usize, limit: &mut f64, best: &mut Vec<(f64, usize)>) {
        if order.is_empty() {
            return;
        }
        let middle = order.len() / 2;
        let i = order[middle] as usize;
        let q = self.points[i];
        let d = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
        if d < *limit {
            let at = best.partition_point(|b| (b.0, b.1) < (d, i));
            best.insert(at, (d, i));
            best.truncate(k);
            if best.len() == k {
                *limit = limit.min(best[k - 1].0);
            }
        }
        let gap = p[axis] - q[axis];
        let (near, far) = if gap < 0.0 { (&order[..middle], &order[middle + 1..]) } else { (&order[middle + 1..], &order[..middle]) };
        self.look(near, 1 - axis, p, k, limit, best);
        if gap * gap < *limit {
            self.look(far, 1 - axis, p, k, limit, best);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comme_en_cherchant_partout() {
        let points: Vec<Point> = (0..400).map(|i| [(i * 37 % 101) as f64, (i * 53 % 97) as f64 + i as f64 * 1e-3]).collect();
        let tree = Tree::new(&points);
        for p in [[3.3, 4.4], [50.0, 90.0], [-10.0, 40.0]] {
            let mut all: Vec<f64> = points.iter().map(|q| (p[0] - q[0]).hypot(p[1] - q[1])).collect();
            all.sort_by(f64::total_cmp);
            let near = tree.near(p, 7, f64::INFINITY);
            assert!(near.iter().zip(&all).all(|(n, d)| (n.0 - d).abs() < 1e-9) && near.len() == 7);
        }
        assert!(tree.nearest([1e4, 1e4], 5.0).is_none());
    }
}
