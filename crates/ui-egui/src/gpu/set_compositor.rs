use std::sync::Weak;

#[cfg(not(target_arch = "wasm32"))]
use super::{GpuBrushStroke, LiveBrush, LiveBrushTarget, PaintTarget};
#[cfg(not(target_arch = "wasm32"))]
use texturecraft_engine::compose::StackKey;

use super::{
    Arc, AtomicBool, CompositeKey, CompositeProgram, CompositeRegion, CompositeSubmission, GPU_COMPOSITE_REFUSED, LayerId, LitEnvironment, NO_COVERED_TEXELS,
    Ordering, Session, n_, view_project,
};

mod composite_availability;
pub(super) use composite_availability::CompositeAvailability;

mod full_redraw;
use full_redraw::FullRedraw;

#[cfg(not(target_arch = "wasm32"))]
mod gpu_below;
#[cfg(not(target_arch = "wasm32"))]
use gpu_below::GpuBelow;

#[cfg(not(target_arch = "wasm32"))]
mod lower_boundary;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use lower_boundary::LowerBoundary;

#[derive(Default)]
pub(super) struct SetCompositor {
    redraw: Option<FullRedraw>,
    redraw_retry: Option<CompositeKey>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) underlay: Option<super::underlay::Underlay>,
    #[cfg(not(target_arch = "wasm32"))]
    gpu_below: Option<GpuBelow>,
    pub(super) current: Option<CompositeKey>,
    pub(super) stroke: Option<u64>,
    /// A pending pipeline for a local dab can retry all dabs over the valid material.
    regional: bool,
    pub(super) rejected: Option<(CompositeKey, &'static str)>,
    pub(super) failed_key: Option<CompositeKey>,
    pub(super) failed: Arc<AtomicBool>,
    pub(super) reason: &'static str,
    pub(super) neutral: bool,
    pub(super) logged_status: Option<(&'static str, &'static str)>,
    /// The environment the current program lights with, when it reads it (P6's Baked Lighting
    /// Environment): a turned or changed environment compiles the program again
    pub(super) environment: Option<LitEnvironment>,
    /// The renderer needs another frame to finish this submission
    pending: super::composite_submission::PendingComposite,
    /// The GPU reported a device error for the last composite, whose dirty tiles were already taken: the next
    /// composite redraws the whole set (no CPU fallback) so what that one missed shows with it
    pub(super) missed: Arc<AtomicBool>,
    /// Whether the renderer has drawn the current hybrid material.
    pub(super) underlay_drawn: Option<Arc<AtomicBool>>,
    /// The padding texels past UV seams the current program continues, None while it pads from island edges
    seam_crossings: Option<Weak<Vec<(u32, u32)>>>,
    /// The current program pads nothing because the set's padding map failed to build
    unpadded: bool,
    /// The padding map's failure is in the session log
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) logged_padding_failure: bool,
}

/// A solid top fill replaces every enabled channel. Draw it alone while the original
/// lower stack warms for the first mask stroke. Partial coverage must keep the stack.
fn covering_fill(project: &texturecraft_engine::core::Project, ts: usize) -> Option<LayerId> {
    use texturecraft_engine::core::{ChannelBlend, LayerKind, MaskBackground, Source};
    let set = project.texture_sets.get(ts)?;
    let (&id, lower) = set.stack.split_last()?;
    let layer = project.layers.get(&id)?;
    let LayerKind::Fill(fill) = &layer.kind else { return None };
    (!lower.is_empty()
        && layer.visible
        && layer.mask.as_ref().is_none_or(|mask| !mask.enabled || (mask.background == MaskBackground::White && mask.effects.is_empty()))
        && layer.geometry_mask.is_none()
        && layer.content_effects.is_empty()
        && fill.projection == Default::default()
        && fill.sampling == Default::default()
        && fill.sources.values().all(|source| matches!(source, Source::Uniform(_)))
        && set.channels.iter().all(|(channel, _)| layer.blend(*channel) == Some(ChannelBlend::default())))
    .then_some(id)
}

/// Whether the set's padding map failed to build: the CPU display then pads nothing, and so does the GPU's
fn padding_failed(cache: &texturecraft_engine::SetCache) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        cache.dilation.worker_error().is_some()
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = cache;
        false
    }
}

impl SetCompositor {
    /// Resubmit the display after a dropped callback. The device may still hold the
    /// lower material; the next plan checks its mesh, resolution and inputs as usual.
    pub(super) fn reset_display(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        let below = self.gpu_below.take();
        *self = Self::default();
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.gpu_below = below;
        }
    }

    pub(super) fn submission(&self, ts: usize, program: Arc<CompositeProgram>) -> CompositeSubmission {
        CompositeSubmission {
            ts,
            program,
            redraw: self.redraw.as_ref().map(|update| update.job.clone()),
            failed: self.failed.clone(),
            pending: self.pending.clone(),
            missed: self.missed.clone(),
            underlay_drawn: self.underlay_drawn.clone(),
            written: Default::default(),
        }
    }

    pub(super) fn uses_gpu(&self) -> bool {
        self.current.is_some() && !self.failed.load(Ordering::Acquire)
    }

    /// Stop keeping material under the paint layer when GPU compositing is refused.
    fn drop_underlay(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.underlay = None;
            self.gpu_below = None;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn keep_lower_material(
        &mut self,
        session: &Session,
        region: Option<CompositeRegion>,
        stroke: Option<u64>,
        program: &mut CompositeProgram,
    ) -> Option<CompositeRegion> {
        let cache = self.gpu_below.as_mut()?;
        let owner = session.doc.project.content_layer(cache.layer).map(|layer| layer.id);
        if session.stroke_active()
            && !(session.stroke_paint_owner() == owner || session.stroke_mask_owner() == Some(session.doc.project.mask_owner(cache.layer)))
        {
            cache.stroke = None;
            return None;
        }

        let finishing_same_stroke = cache.stroke.is_some() && cache.stroke == self.stroke;
        let dirty = if stroke.is_some() || finishing_same_stroke { region } else { None };
        program.cache_material_below(cache.boundary.layer, cache.identity.clone(), cache.view.shift, dirty);
        cache.stroke = stroke;
        dirty
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn gpu_below(&self) -> Option<(LayerId, &Arc<()>)> {
        self.gpu_below.as_ref().map(|cache| (cache.layer, &cache.identity))
    }

    fn partial_redraw(&self) -> bool {
        self.redraw.as_ref().is_some_and(|redraw| redraw.job.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shows_partial_rows())
    }

    pub(super) fn uses_underlay(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.underlay.is_some() && self.uses_gpu()
        }

        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }

    pub(super) fn plan(
        &mut self,
        session: &Session,
        ts: usize,
        shift: u32,
        availability: CompositeAvailability,
        mask: Option<LayerId>,
        underlay_budget: u64,
    ) -> Result<Option<Arc<CompositeProgram>>, &'static str> {
        let submitted = self.pending.get().cloned();
        let waited = submitted.is_some();
        if waited {
            self.pending = Arc::default();
        }

        let cache = session.caches.get(ts).ok_or(n_("The texture set is missing."))?;
        let key = CompositeKey { mesh: session.mesh_id, revision: cache.material_revision, size: cache.size, shift };
        #[cfg(not(target_arch = "wasm32"))]
        if self
            .gpu_below
            .as_ref()
            .is_some_and(|below| ts != session.ts() || mask.is_some() || session.solo.is_some() || session.selected_layer() != Some(below.layer))
        {
            self.gpu_below = None;
        }
        if self.failed.load(Ordering::Acquire) {
            self.failed_key = self.current;
            self.failed = Arc::default();
            self.stroke = None;
        }
        if !availability.reason.is_empty() {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.underlay = None;
                if !availability.temporarily_hidden {
                    self.gpu_below = None;
                }
            }
            #[cfg(target_arch = "wasm32")]
            let _ = availability.temporarily_hidden;
            self.redraw = None;
            return Err(availability.reason);
        }

        if self.failed_key == Some(key) {
            self.drop_underlay();
            return Err(GPU_COMPOSITE_REFUSED);
        }

        // Until the dense map is built the display pads from island edges, then draws again across seams
        let seams = mask.is_none() && cache.dilation.needs_seam_padding();
        let seam_crossings = seams.then(|| cache.dilation.seam_crossings()).flatten();

        let edits_view = !session.quick_mask.editing && mask.is_none_or(|id| session.stroke_mask_owner() == Some(session.doc.project.mask_owner(id)));
        let padding = mask.is_none().then(|| cache.dilation.mixed_coverage()).flatten();
        let uncovered = mask.is_none() && !cache.dilation.fully_covered() && padding.is_none();
        let unpadded = mask.is_none() && padding_failed(cache);
        let padding = padding.filter(|_| !unpadded);

        // A set fed by another set's stroke that is rejected for its material or coverage shows the stroke on release
        let fed = session.stroke_texture_set() != Some(ts);
        let fed_rejected = fed && (uncovered || self.rejected.is_some_and(|(rejected, _)| rejected == key));
        let stroke = session.pending_display_stroke(ts).filter(|_| edits_view && !fed_rejected);
        if edits_view && session.stroke_texture_set() == Some(ts) && stroke.is_none() {
            return Err(n_("This painting tool uses CPU compositing."));
        }

        if uncovered {
            self.drop_underlay();
            return Err(NO_COVERED_TEXELS);
        }

        let stroke_id = stroke.map(|(id, _)| id);
        #[cfg(not(target_arch = "wasm32"))]
        if mask.is_none() && ts == session.ts() && session.solo.is_none() {
            self.gpu_below = GpuBelow::refresh(self.gpu_below.take(), session, ts, key);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let underlay_layer = if mask.is_none()
            && ts == session.ts()
            && session.solo.is_none()
            && underlay_budget > 0
            && (self.current != Some(key) || self.underlay.is_some())
        {
            self.gpu_below
                .as_ref()
                .filter(|below| {
                    session.stroke_paint_owner().is_none_or(|owner| session.doc.project.content_layer(below.layer).is_some_and(|layer| owner == layer.id))
                })
                .map(|below| (below.layer, below.boundary.first))
        } else {
            None
        };
        #[cfg(not(target_arch = "wasm32"))]
        let same_underlay = {
            let selected = underlay_layer.map(|(layer, _)| layer);
            let same_selection = self.underlay.as_ref().is_none_or(|underlay| underlay.matches_selection(session, selected));
            if !same_selection {
                self.underlay = None;
            }
            same_selection && self.underlay.as_ref().is_none_or(|underlay| underlay.matches_environment(session))
        };
        #[cfg(target_arch = "wasm32")]
        let same_underlay = {
            let _ = underlay_budget;
            true
        };

        // A program lit by the environment is current only while the environment stays as it was
        let underlay_drawn = self.underlay_drawn.as_ref().is_none_or(|drawn| drawn.load(Ordering::Acquire));

        // If the frame was dropped before drawing, its acknowledgement has only this owner
        let dropped = self.underlay_drawn.as_ref().is_some_and(|drawn| Arc::strong_count(drawn) == 1 && !drawn.load(Ordering::Acquire));
        let same_seams = self.seam_crossings.as_ref().map(Weak::as_ptr) == seam_crossings.as_ref().map(Arc::as_ptr) && self.unpadded == unpadded;
        let same_inputs = self.current == Some(key) && same_underlay && same_seams && self.environment.as_ref().is_none_or(|lit| lit.matches(session));
        let same_material = same_inputs && !dropped;

        // A redraw drawn in place is either resumed below or replaced by a whole new one
        let partial_redraw = self.partial_redraw();
        let current = same_material && !waited && !partial_redraw;
        let unchanged_stroke = self.stroke == stroke_id;
        let settled = unchanged_stroke && stroke.is_none_or(|(_, tiles)| tiles.is_empty());

        if same_material
            && waited
            && unchanged_stroke
            && stroke.is_none()
            && !self.missed.load(Ordering::Acquire)
            && let Some(redraw) = &self.redraw
            && redraw.selection == session.selected_layer()
        {
            return Ok(Some(redraw.program.clone()));
        }

        // Another deferred submission resumes its program while the material is unchanged
        if self.redraw.is_none()
            && same_inputs
            && settled
            && !self.missed.load(Ordering::Acquire)
            && let Some(program) = submitted
        {
            return Ok(Some(program));
        }

        let had_redraw = self.redraw.take().is_some();
        let device_missed = self.missed.load(Ordering::Acquire);
        let retry_redraw = had_redraw && device_missed && same_material;
        if retry_redraw && self.redraw_retry == Some(key) {
            // The caller takes current to replay all ready CPU tiles once
            self.failed_key = Some(key);
            self.drop_underlay();
            return Err(GPU_COMPOSITE_REFUSED);
        }

        if retry_redraw {
            self.redraw_retry = Some(key);
        } else if !waited {
            self.redraw_retry = None;
        }
        let interrupted = had_redraw && waited;
        if current && !retry_redraw && settled {
            return Ok(None);
        }

        // A composite that failed on the device left its tiles off the display texture
        let missed = self.missed.swap(false, Ordering::AcqRel) || interrupted || partial_redraw;
        let rejected = self.rejected.filter(|(rejected, _)| *rejected == key).map(|(_, reason)| reason);
        #[cfg(not(target_arch = "wasm32"))]
        let can_try_underlay = underlay_layer.is_some();
        #[cfg(target_arch = "wasm32")]
        let can_try_underlay = false;
        if stroke.is_none()
            && !can_try_underlay
            && let Some(reason) = rejected
        {
            return Err(reason);
        }

        let changed_tiles = if current
            && !missed
            && underlay_drawn
            && (unchanged_stroke || self.stroke.is_none())
            && let Some((_, tiles)) = stroke
        {
            Some(tiles)
        } else if waited && same_material && self.regional && unchanged_stroke && stroke.is_some() && !missed && underlay_drawn {
            session.active_stroke_tiles()
        } else if stroke.is_none()

            // Only over a preview the renderer accepted: a pending one never wrote its tiles
            && !waited
            && !missed
            && underlay_drawn
            && same_underlay

            // Padding newly continued across seams reaches beyond the stroke's tiles
            && same_seams
            && let Some(previous_id) = self.stroke
            && let Some(previous) = self.current.filter(|old| old.mesh == key.mesh && old.size == key.size && old.shift == key.shift)
        {
            session.finished_display_stroke(ts, previous_id, previous.revision)
        } else {
            None
        };
        let region = changed_tiles
            .and_then(|tiles| CompositeRegion::from_tiles(tiles.iter().copied()))
            .map(|r| if padding.is_some() { r.expanded(texturecraft_engine::session::DISPLAY_PADDING) } else { r });
        if changed_tiles.is_some() && region.is_none() {
            self.current = Some(key);
            self.stroke = stroke_id;
            return Ok(None);
        }

        let preview = stroke.and_then(|_| {
            // Neighbourhood stages can sample uncommitted sparse dabs beyond the output region
            let project = &session.doc.project;
            let anchors = project
                .texture_sets
                .get(ts)
                .is_some_and(|set| project.render_tree(&set.stack).iter().any(|layer| project.layers.get(layer).is_some_and(|layer| layer.reads_anchor())));
            let bounds = if session.device_stroke().is_none() && (anchors || texturecraft_engine::compose::stack_reads_neighbours(project, ts)) {
                None
            } else {
                region.map(|r| r.expanded(texturecraft_engine::texel::TILE).bounds())
            };
            session.display_stroke_pixels(ts, bounds)
        });
        let pixels = preview.as_ref().unwrap_or(&session.doc.pixels);

        // The stroke's coverage serves every set it feeds, in the same texels
        #[cfg(not(target_arch = "wasm32"))]
        let brush = if let Some(brush) = session.device_stroke().filter(|_| stroke.is_some()) {
            let coverage = brush.stroke.as_any().downcast_ref::<GpuBrushStroke>().ok_or(n_("This painting tool uses CPU compositing."))?;
            let target = match brush.target {
                PaintTarget::Layer(layer) if brush.erase => {
                    // The channels the commit erases; their values are unused
                    let channels = texturecraft_engine::paint::commit::commit_channels(&session.doc.pixels, layer, brush.values, true);
                    LiveBrushTarget::Layer { layer, values: channels.into_iter().map(|channel| (channel, [0.0; 3])).collect() }
                }
                PaintTarget::Layer(layer) => LiveBrushTarget::Layer { layer, values: brush.values.clone() },

                // A clone or smudge paints its carried values, not the tool's mask image
                PaintTarget::Mask(effect) => {
                    let image = brush.mask_image.filter(|_| !brush.pickup).map(str::to_owned);
                    LiveBrushTarget::Mask { effect, value: brush.mask_value, image }
                }
            };
            let carried = coverage.carried();
            if brush.pickup && carried.is_none() {
                return Err(n_("This painting tool uses CPU compositing."));
            }

            Some(LiveBrush { target, opacity: brush.opacity, erase: brush.erase, alpha: coverage.view(), stencil: coverage.stencil(), carried })
        } else {
            None
        };
        #[cfg(target_arch = "wasm32")]
        let brush = None;
        let mut project = view_project(session, mask.is_some());
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(roots) = self.gpu_below.as_ref().and_then(|below| below.boundary.expanded.as_ref()) {
            project.to_mut().texture_sets[ts].stack.clone_from(roots);
        }
        if mask.is_none()
            && stroke.is_none()
            && let Some(layer) = covering_fill(&project, ts)
        {
            let stack = &mut project.to_mut().texture_sets[ts].stack;
            stack.clear();
            stack.push(layer);
        }
        let program = match mask {
            Some(owner) => CompositeProgram::try_compile_mask_preview(&project, pixels, ts, owner, region, brush.clone()),
            None => match rejected.filter(|_| stroke.is_none() || can_try_underlay) {
                Some(reason) => Err(reason),
                None => CompositeProgram::try_compile_with_brush(&project, pixels, ts, region, brush.clone()),
            },
        };
        #[cfg(not(target_arch = "wasm32"))]
        let mut below_dirty = None;
        let mut program = match program {
            Ok(program) => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let mut program = program;
                    self.underlay = None;
                    if mask.is_none() && ts == session.ts() && session.solo.is_none() {
                        below_dirty = self.keep_lower_material(session, region, stroke_id, &mut program);
                    } else {
                        self.gpu_below = None;
                    }
                    program
                }
                #[cfg(target_arch = "wasm32")]
                program
            }
            Err(reason) => {
                if stroke_id.is_none() {
                    self.rejected = Some((key, reason));
                }
                #[cfg(not(target_arch = "wasm32"))]
                if let Some((layer, first)) = underlay_layer {
                    let Ok(mut suffix) = CompositeProgram::try_compile_above(&project, pixels, ts, first, region, brush.clone()) else {
                        self.underlay = None;
                        return Err(reason);
                    };

                    let lower = project.texture_sets[ts].stack.get(..first).ok_or(reason)?;
                    let material = super::underlay::Underlay::material(&mut self.underlay, session, ts, (layer, lower), key, underlay_budget).ok_or(reason)?;
                    suffix.set_material_underlay(material)?;
                    suffix
                } else {
                    self.underlay = None;
                    return Err(reason);
                }
                #[cfg(target_arch = "wasm32")]
                return Err(reason);
            }
        };
        if let Some(tiles) = changed_tiles {
            let margin = if padding.is_some() { texturecraft_engine::session::DISPLAY_PADDING } else { 0 };
            program.separate_dirty_tiles(tiles, key.size, shift, margin);
        }
        if let Some(padding) = &padding {
            program.set_coverage(padding.clone(), texturecraft_engine::session::DISPLAY_PADDING);
        }
        if let Err(reason) = program.set_surface_inputs(&session.mesh, &cache.gbuf, session.doc.baked.get(&ts)) {
            if stroke_id.is_none() {
                self.rejected = Some((key, reason));
            }
            return Err(reason);
        }

        if let Some(crossed) = &seam_crossings {
            program.set_seam_crossings(Arc::clone(crossed), cache.size);
        }

        program.set_tile_images(&session.images);
        #[cfg(not(target_arch = "wasm32"))]
        if program.has_material_below()
            && let Some(cache_below) = &self.gpu_below
            && let Ok(mut suffix) = CompositeProgram::try_compile_above(&project, pixels, ts, cache_below.boundary.first, below_dirty, brush)
        {
            if let Some(padding) = padding {
                suffix.set_coverage(padding, texturecraft_engine::session::DISPLAY_PADDING);
            }
            if suffix.set_surface_inputs(&session.mesh, &cache.gbuf, session.doc.baked.get(&ts)).is_ok() {
                // The suffix draws the same outputs, the seam copy's occlusion inputs among them
                if let Some(crossed) = &seam_crossings {
                    suffix.set_seam_crossings(Arc::clone(crossed), cache.size);
                }
                suffix.set_tile_images(&session.images);
                program.set_cached_suffix(suffix);
            }
        }
        self.regional = program.region().is_some();
        self.environment = program.environment().map(|_| LitEnvironment::of(session));
        self.neutral = program.is_neutral();
        if !current {
            self.failed = Arc::default();
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.underlay_drawn = self.underlay.as_ref().map(|_| Arc::default());
            }
        }
        let program = Arc::new(program);
        const STAGED_REDRAW_MIN_TEXELS: u64 = 4096 * 4096;
        let display_texels = u64::from((key.size.0 >> shift).max(1)) * u64::from((key.size.1 >> shift).max(1));
        if !cfg!(target_arch = "wasm32")
            && display_texels >= STAGED_REDRAW_MIN_TEXELS
            && mask.is_none()
            && self.stroke.is_none()
            && stroke.is_none()
            && self.underlay_drawn.is_none()
            && program.supports_material_strips()
        {
            self.redraw = Some(FullRedraw { selection: session.selected_layer(), program: program.clone(), job: Arc::default() });
        }
        self.current = Some(key);
        self.stroke = stroke_id;
        self.seam_crossings = seam_crossings.as_ref().map(Arc::downgrade);
        self.unpadded = unpadded;
        self.pending = Arc::default();
        Ok(Some(program))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use serde_json::json;
    use texturecraft_engine::{execute, geom::primitives};

    #[test]
    fn filter_and_generator_edits_keep_the_same_lower_material_inside_a_folder() {
        let mut session = Session::new_project("Nested material", primitives::plane(1.0, 1), "builtin:plane", None, 128).unwrap();
        execute(&mut session, "layer.add.fill", &json!({"color":[0.3,0.2,0.7]})).unwrap();
        let lower = session.selected_layer().unwrap();
        execute(&mut session, "layer.add.fill", &json!({"color":[0.8,0.4,0.1]})).unwrap();
        let upper = session.selected_layer().unwrap();
        execute(&mut session, "layer.group", &json!({"layers":[lower.0,upper.0]})).unwrap();
        let folder = session.selected_layer().unwrap();
        execute(&mut session, "layer.select", &json!({"layer":upper.0})).unwrap();
        let mut compositor = SetCompositor::default();
        let mut plan = |s: &Session| {
            let program = compositor.plan(s, 0, 0, CompositeAvailability::default(), None, 0).unwrap();
            let below = compositor.gpu_below.as_ref().unwrap();
            (below.identity.clone(), below.boundary.layer, program.is_some_and(|p| p.has_material_below()))
        };
        let (original, cut, _) = plan(&session);

        assert_eq!(cut, upper);
        for (command, args) in [
            ("effect.add.filter", json!({"target":"content","filter":"blur","intensity":0.3})),
            ("mask.add.black", json!({})),
            ("effect.add.generator", json!({"generator":"position"})),
        ] {
            execute(&mut session, command, &args).unwrap();
            let (after, cut, attached) = plan(&session);
            assert!(Arc::ptr_eq(&original, &after) && cut == upper && attached, "{command}");
        }
        execute(&mut session, "effect.add.filter", &json!({"layer":lower.0,"target":"content","filter":"blur","intensity":0.4})).unwrap();

        assert!(!Arc::ptr_eq(&original, &plan(&session).0), "editing a lower sibling must invalidate its cached pixels");
        execute(&mut session, "mask.add.black", &json!({"layer":folder.0})).unwrap();
        let cut = LowerBoundary::for_layer(&session.doc.project, 0, upper).unwrap();

        assert_eq!(cut.layer, folder, "a masked folder needs its own complete blend");
    }

    #[test]
    fn failed_staged_redraw_retries_then_releases_the_set_to_cpu_composition() {
        let mut session = Session::new_project("Redraw retry", primitives::plane(1.0, 1), "builtin:plane", None, 128).unwrap();
        let mut link = crate::gpu::tests::link();
        link.gpu_composite_enabled = true;
        link.compositors.push(SetCompositor::default());
        let plan = |link: &mut crate::gpu::GpuLink, session: &mut Session| {
            let mut out = crate::gpu::SceneSync::default();
            link.plan_gpu_composites(session, 0, false, false, &mut out, 0.0);
            out.composites
        };
        let program = plan(&mut link, &mut session).remove(0).program;
        session.caches[0].dirty.remove(&(0, 0));
        session.caches[0].upload.clear();
        for first in [true, false] {
            let compositor = &mut link.compositors[0];
            compositor.redraw = Some(FullRedraw { selection: session.selected_layer(), program: program.clone(), job: Arc::default() });
            compositor.missed.store(true, Ordering::Release);
            let next = plan(&mut link, &mut session);
            if first {
                assert!(!next.is_empty(), "an unchanged frame must replace the failed redraw");
            } else {
                assert!(next.is_empty());
                assert!(!link.compositors[0].uses_gpu());
                assert!(session.caches[0].upload.contains(&(0, 0)), "ready CPU pixels replace the missing GPU display");
            }
        }
        session.caches[0].upload.clear();

        assert!(plan(&mut link, &mut session).is_empty());
        assert!(session.caches[0].upload.is_empty(), "a settled refusal replays the CPU tiles only once");
    }

    #[test]
    fn a_dropped_redraw_drawn_in_place_is_replaced_by_a_whole_redraw() {
        let mut session = Session::new_project("Partial redraw", primitives::plane(1.0, 1), "builtin:plane", None, 128).unwrap();
        let mut link = crate::gpu::tests::link();
        link.gpu_composite_enabled = true;
        link.compositors.push(SetCompositor::default());
        let mut out = crate::gpu::SceneSync::default();
        link.plan_gpu_composites(&mut session, 0, false, false, &mut out, 0.0);
        let program = out.composites.remove(0).program;
        let job = Arc::new(std::sync::Mutex::new(texturecraft_render::renderer::MaterialRedraw::drawn_in_place(64)));
        link.compositors[0].redraw = Some(FullRedraw { selection: session.selected_layer(), program, job });

        // The frame that would have resumed it was dropped: the display holds new and older rows
        let mut out = crate::gpu::SceneSync::default();
        link.plan_gpu_composites(&mut session, 0, false, false, &mut out, 0.0);

        assert_eq!(out.composites.len(), 1, "an unchanged material must not keep a half-drawn display");
    }

    #[test]
    fn choosing_cpu_compositing_during_a_redraw_drawn_in_place_replays_the_ready_tiles() {
        let mut session = Session::new_project("Partial redraw on CPU", primitives::plane(1.0, 1), "builtin:plane", None, 128).unwrap();
        let mut link = crate::gpu::tests::link();
        link.gpu_composite_enabled = true;
        link.compositors.push(SetCompositor::default());
        let mut out = crate::gpu::SceneSync::default();
        link.plan_gpu_composites(&mut session, 0, false, false, &mut out, 0.0);
        let program = out.composites.remove(0).program;
        session.caches[0].dirty.remove(&(0, 0));
        session.caches[0].upload.clear();
        let job = Arc::new(std::sync::Mutex::new(texturecraft_render::renderer::MaterialRedraw::drawn_in_place(64)));
        link.compositors[0].redraw = Some(FullRedraw { selection: session.selected_layer(), program, job });

        link.prefer_gpu_layers = false;
        link.plan_gpu_composites(&mut session, 0, false, false, &mut crate::gpu::SceneSync::default(), 0.0);

        assert!(session.caches[0].upload.contains(&(0, 0)), "the CPU replaces the rows the redraw had not drawn yet");
    }

    #[test]
    fn selecting_empty_paint_prepares_material_even_when_the_display_is_current() {
        let mut session = Session::new_project("Preparing lower material", primitives::plane(1.0, 1), "builtin:plane", None, 128).unwrap();
        let bottom = session.doc.project.texture_sets[0].stack[0];
        execute(&mut session, "layer.add.fill", &json!({"color":[0.3,0.2,0.7]})).unwrap();
        execute(&mut session, "layer.add.paint", &json!({})).unwrap();
        let paint = session.selected_layer().unwrap();
        execute(&mut session, "layer.select", &json!({"layer":bottom.0})).unwrap();
        let mut compositor = SetCompositor::default();

        assert!(compositor.plan(&session, 0, 0, CompositeAvailability::default(), None, 0).unwrap().is_some());
        assert!(compositor.gpu_below().is_none());

        execute(&mut session, "layer.select", &json!({"layer":paint.0})).unwrap();

        assert!(compositor.plan(&session, 0, 0, CompositeAvailability::default(), None, 0).unwrap().is_none(), "selection alone does not redraw the display");
        assert_eq!(compositor.gpu_below().map(|(layer, _)| layer), Some(paint), "the settled display still needs the selected layer's cache");

        let (_, before) = compositor.gpu_below().unwrap();
        let before = before.clone();
        compositor.reset_display();

        assert!(compositor.plan(&session, 0, 0, CompositeAvailability::default(), None, 0).unwrap().is_some());
        assert!(Arc::ptr_eq(&before, compositor.gpu_below().unwrap().1));
        let auxiliary = CompositeAvailability { reason: "Auxiliary view", temporarily_hidden: true };

        assert!(compositor.plan(&session, 0, 0, auxiliary, None, 0).is_err());
        let (_, after) = compositor.gpu_below().unwrap();

        assert!(Arc::ptr_eq(&before, after), "a temporary auxiliary view leaves the prepared material's identity intact");
    }
}
