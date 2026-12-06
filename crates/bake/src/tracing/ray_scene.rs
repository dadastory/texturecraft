use super::{Hemisphere, Query, Ray};
use crate::BakeError;
use texturecraft_geom::Hit;

pub trait RayScene: Send {
    fn closest(&mut self, mesh: usize, rays: &[Ray], ignore_backface: bool) -> Result<Vec<Option<Hit>>, BakeError>;

    /// Return one row per pass, in pass order, with one result per query in each row.
    fn hemispheres(&mut self, passes: &[Hemisphere], queries: &[Query]) -> Result<Vec<Vec<[f32; 4]>>, BakeError>;
}
