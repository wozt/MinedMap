//! Read-only world-border geometry. Coordinates are Minecraft blocks.
use crate::cache::Key;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
	pub x: f64,
	pub z: f64,
	pub diameter: f64,
}
impl Border {
	pub fn new(x: f64, z: f64, diameter: f64) -> Option<Self> {
		(x.is_finite() && z.is_finite() && diameter.is_finite() && diameter >= 0.0)
			.then_some(Self { x, z, diameter })
	}
	pub fn bounds(self) -> [f64; 4] {
		let r = self.diameter / 2.0;
		[self.x - r, self.z - r, self.x + r, self.z + r]
	}
	pub fn intersects(self, x: f64, z: f64, size: f64) -> bool {
		let [l, t, r, b] = self.bounds();
		self.diameter > 0.0 && x < r && x + size > l && z < b && z + size > t
	}
	pub fn chunk(self, k: Key) -> bool {
		self.intersects(f64::from(k.x) * 16.0, f64::from(k.z) * 16.0, 16.0)
	}
	pub fn region(self, x: i32, z: i32) -> bool {
		self.intersects(f64::from(x) * 512.0, f64::from(z) * 512.0, 512.0)
	}
	pub fn tile(self, level: u8, x: i32, z: i32) -> bool {
		if !(1..=9).contains(&level) {
			return false;
		}
		let size = f64::from(64u32 << (level - 1));
		self.intersects(f64::from(x) * size, f64::from(z) * size, size)
	}
	pub fn block(self, x: i32, z: i32) -> bool {
		self.intersects(f64::from(x), f64::from(z), 1.0)
	}
	pub fn column(self, k: Key, x: i32, z: i32) -> bool {
		self.block(k.x * 16 + x, k.z * 16 + z)
	}
	pub fn json(self) -> serde_json::Value {
		let [min_x, min_z, max_x, max_z] = self.bounds();
		serde_json::json!({"center_x":self.x,"center_z":self.z,"diameter":self.diameter,"min_x":min_x,"min_z":min_z,"max_x":max_x,"max_z":max_z})
	}
	// Record intentionally omitted columns in the existing biome grid. The
	// sentinel is never presented to HTTP clients. This keeps maps-v4 readable
	// without a format migration, and lets missingrender repair an expansion.
	pub fn mask(self, k: Key, map: &mut [u8], light: &mut image::RgbaImage, names: &mut [String]) {
		for z in 0..16 {
			for x in 0..16 {
				if !self.column(k, x, z) {
					let i = (z * 16 + x) as usize;
					map[i * 11..i * 11 + 11].fill(0);
					light.put_pixel(x as u32, z as u32, image::Rgba([0, 0, 0, 0]));
					names[i] = OMITTED.to_owned();
				}
			}
		}
	}
}
pub const OMITTED: &str = "@minedmap:border-omitted:0065";
#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn border_geometry() {
		let b = Border::new(-8.5, 8.5, 17.0).unwrap();
		assert_eq!(b.bounds(), [-17.0, 0.0, 0.0, 17.0]);
		assert!(b.chunk(Key {
			dim: 0,
			x: -2,
			z: 0
		}));
		assert!(!b.chunk(Key { dim: 0, x: 0, z: 0 }));
		assert!(b.region(-1, 0));
		assert!(!b.region(0, 0));
		assert!(b.tile(1, -1, 0));
		assert!(!b.tile(9, 0, 0));
		assert!(!Border::new(0.0, 0.0, 0.0).unwrap().block(0, 0));
		assert!(Border::new(f64::NAN, 0.0, 1.0).is_none());
	}
	#[test]
	fn mask_partial() {
		let b = Border::new(8.0, 8.0, 8.0).unwrap();
		let k = Key { dim: 0, x: 0, z: 0 };
		let mut a = vec![255; 2816];
		let mut l = image::RgbaImage::from_pixel(16, 16, image::Rgba([255; 4]));
		let mut n = vec!["biome".to_owned(); 256];
		b.mask(k, &mut a, &mut l, &mut n);
		assert_eq!(n.iter().filter(|v| v.as_str() == OMITTED).count(), 192);
		assert_eq!(a[5], 0);
		assert_eq!(a[(4 * 16 + 4) * 11 + 5], 255);
		assert_eq!(l.get_pixel(0, 0).0, [0; 4]);
	}
}
