use crate::pool::TextureDesc;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureId(pub u32);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TextureRole {
    External,
    Transient,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PassKind {
    CopyBackdrop,
    Blur { radius: u32 },
    Composite,
    Present,
    CustomViewport { viewport_id: u64, clear_depth: bool },
    TextureInspect { channel_mask: u8, mip_level: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub name: String,
    pub reads: Vec<TextureId>,
    pub writes: Vec<TextureId>,
    pub kind: PassKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    pub desc: TextureDesc,
    pub role: TextureRole,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    ReadBeforeWrite { texture: TextureId, pass: String },
    DoubleWrite { texture: TextureId, pass: String },
    Cycle,
    UnknownTexture { texture: TextureId, pass: String },
    Empty,
}

impl core::fmt::Display for GraphError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ReadBeforeWrite { texture, pass } => write!(
                f,
                "pass {pass:?} reads texture {} before it is written",
                texture.0
            ),
            Self::DoubleWrite { texture, pass } => {
                write!(
                    f,
                    "texture {} is written twice, last by {pass:?}",
                    texture.0
                )
            }
            Self::Cycle => write!(f, "the passes form a cycle"),
            Self::UnknownTexture { texture, pass } => {
                write!(f, "pass {pass:?} refers to unknown texture {}", texture.0)
            }
            Self::Empty => write!(f, "the graph is empty"),
        }
    }
}

impl std::error::Error for GraphError {}

#[derive(Clone, Debug, PartialEq)]
pub struct Lifetime {
    pub texture: TextureId,
    pub first_use: usize,
    pub last_use: usize,
    pub role: TextureRole,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledGraph {
    pub passes: Vec<Pass>,
    pub lifetimes: Vec<Lifetime>,
}

impl CompiledGraph {
    #[must_use]
    pub fn passes_for(&self, texture: TextureId) -> Vec<usize> {
        self.passes
            .iter()
            .enumerate()
            .filter(|(_, pass)| pass.reads.contains(&texture) || pass.writes.contains(&texture))
            .map(|(index, _)| index)
            .collect()
    }

    #[must_use]
    pub fn lifetime(&self, texture: TextureId) -> Option<&Lifetime> {
        self.lifetimes.iter().find(|life| life.texture == texture)
    }

    #[must_use]
    pub fn expiring_after(&self, pass_index: usize) -> Vec<TextureId> {
        self.lifetimes
            .iter()
            .filter(|life| life.last_use == pass_index && life.role == TextureRole::Transient)
            .map(|life| life.texture)
            .collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct RenderGraph {
    textures: Vec<Texture>,
    passes: Vec<Pass>,
}

impl RenderGraph {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_texture(&mut self, desc: TextureDesc, role: TextureRole) -> TextureId {
        let id = TextureId(self.textures.len() as u32);
        self.textures.push(Texture { desc, role });
        id
    }

    pub fn add_pass(
        &mut self,
        name: impl Into<String>,
        kind: PassKind,
        reads: &[TextureId],
        writes: &[TextureId],
    ) {
        self.passes.push(Pass {
            name: name.into(),
            reads: reads.to_vec(),
            writes: writes.to_vec(),
            kind,
        });
    }

    #[must_use]
    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    #[must_use]
    pub fn pass_count(&self) -> usize {
        self.passes.len()
    }

    #[must_use]
    pub fn texture_desc(&self, texture: TextureId) -> Option<TextureDesc> {
        self.textures
            .get(texture.0 as usize)
            .map(|entry| entry.desc)
    }

    pub fn compile(&self) -> Result<CompiledGraph, GraphError> {
        if self.passes.is_empty() {
            return Err(GraphError::Empty);
        }
        let order = self.topological_order()?;
        let ordered: Vec<Pass> = order
            .iter()
            .map(|index| self.passes[*index].clone())
            .collect();

        let tex_count = self.textures.len();
        let mut written = vec![false; tex_count];
        let mut usage: Vec<Option<(usize, usize)>> = vec![None; tex_count];

        for (index, pass) in ordered.iter().enumerate() {
            for &texture in &pass.reads {
                let tex_idx = texture.0 as usize;
                let Some(entry) = self.textures.get(tex_idx) else {
                    return Err(GraphError::UnknownTexture {
                        texture,
                        pass: pass.name.clone(),
                    });
                };
                if entry.role == TextureRole::Transient && !written[tex_idx] {
                    return Err(GraphError::ReadBeforeWrite {
                        texture,
                        pass: pass.name.clone(),
                    });
                }
                match &mut usage[tex_idx] {
                    Some((_, last)) => *last = index,
                    slot @ None => *slot = Some((index, index)),
                }
            }
            for &texture in &pass.writes {
                let tex_idx = texture.0 as usize;
                let Some(entry) = self.textures.get(tex_idx) else {
                    return Err(GraphError::UnknownTexture {
                        texture,
                        pass: pass.name.clone(),
                    });
                };
                if entry.role == TextureRole::Transient && written[tex_idx] {
                    return Err(GraphError::DoubleWrite {
                        texture,
                        pass: pass.name.clone(),
                    });
                }
                written[tex_idx] = true;
                match &mut usage[tex_idx] {
                    Some((_, last)) => *last = index,
                    slot @ None => *slot = Some((index, index)),
                }
            }
        }

        let mut lifetimes = Vec::with_capacity(tex_count);
        for (tex_idx, span) in usage.into_iter().enumerate() {
            if let Some((first_use, last_use)) = span {
                lifetimes.push(Lifetime {
                    texture: TextureId(tex_idx as u32),
                    first_use,
                    last_use,
                    role: self.textures[tex_idx].role,
                });
            }
        }
        Ok(CompiledGraph {
            passes: ordered,
            lifetimes,
        })
    }

    fn topological_order(&self) -> Result<Vec<usize>, GraphError> {
        let mut writer: Vec<Option<usize>> = vec![None; self.textures.len()];
        for (index, pass) in self.passes.iter().enumerate() {
            for &texture in &pass.writes {
                let tex_idx = texture.0 as usize;
                if self
                    .textures
                    .get(tex_idx)
                    .is_some_and(|entry| entry.role == TextureRole::Transient)
                {
                    writer[tex_idx] = Some(index);
                }
            }
        }
        let pass_count = self.passes.len();
        let mut visited = vec![0u8; pass_count];
        let mut order = Vec::with_capacity(pass_count);
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for start in 0..pass_count {
            if visited[start] != 0 {
                continue;
            }
            visited[start] = 1;
            stack.push((start, 0));
            while let Some((index, next_read)) = stack.last_mut() {
                let reads = &self.passes[*index].reads;
                if *next_read < reads.len() {
                    let texture = reads[*next_read];
                    *next_read += 1;
                    if let Some(producer) = writer.get(texture.0 as usize).copied().flatten()
                        && producer != *index
                    {
                        match visited[producer] {
                            2 => {}
                            1 => return Err(GraphError::Cycle),
                            _ => {
                                visited[producer] = 1;
                                stack.push((producer, 0));
                            }
                        }
                    }
                } else {
                    visited[*index] = 2;
                    order.push(*index);
                    stack.pop();
                }
            }
        }
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pool::TextureFormat;

    fn desc(width: u32, height: u32) -> TextureDesc {
        TextureDesc::new(width, height, TextureFormat::Rgba16f)
    }

    fn frosted_graph() -> RenderGraph {
        let mut graph = RenderGraph::new();
        let swapchain = graph.add_texture(desc(1920, 1080), TextureRole::External);
        let scratch = graph.add_texture(desc(960, 540), TextureRole::Transient);
        let blurred = graph.add_texture(desc(960, 540), TextureRole::Transient);
        let composed = graph.add_texture(desc(1920, 1080), TextureRole::External);
        graph.add_pass("copy", PassKind::CopyBackdrop, &[swapchain], &[scratch]);
        graph.add_pass(
            "blur",
            PassKind::Blur { radius: 24 },
            &[scratch],
            &[blurred],
        );
        graph.add_pass("composite", PassKind::Composite, &[blurred], &[composed]);
        graph.add_pass("present", PassKind::Present, &[composed], &[swapchain]);
        graph
    }

    #[test]
    fn a_frosted_graph_compiles_into_a_sane_order() {
        let graph = frosted_graph();
        let compiled = graph.compile().unwrap();
        let names: Vec<&str> = compiled
            .passes
            .iter()
            .map(|pass| pass.name.as_str())
            .collect();
        assert_eq!(names, vec!["copy", "blur", "composite", "present"]);
    }

    #[test]
    fn a_transient_texture_is_released_after_its_last_reader() {
        let graph = frosted_graph();
        let compiled = graph.compile().unwrap();
        let scratch = TextureId(1);
        let blurred = TextureId(2);
        let expiring = compiled.expiring_after(1);
        assert!(expiring.contains(&scratch));
        let expiring = compiled.expiring_after(2);
        assert!(expiring.contains(&blurred));
    }

    #[test]
    fn reading_a_texture_before_it_is_written_is_rejected() {
        let mut graph = RenderGraph::new();
        let a = graph.add_texture(desc(64, 64), TextureRole::Transient);
        let b = graph.add_texture(desc(64, 64), TextureRole::Transient);
        graph.add_pass("read", PassKind::Blur { radius: 4 }, &[a], &[b]);
        let error = graph.compile().unwrap_err();
        assert!(matches!(error, GraphError::ReadBeforeWrite { .. }));
    }

    #[test]
    fn writing_a_texture_twice_is_rejected() {
        let mut graph = RenderGraph::new();
        let a = graph.add_texture(desc(64, 64), TextureRole::Transient);
        graph.add_pass("first", PassKind::Blur { radius: 4 }, &[], &[a]);
        graph.add_pass("second", PassKind::Blur { radius: 4 }, &[], &[a]);
        let error = graph.compile().unwrap_err();
        assert!(matches!(error, GraphError::DoubleWrite { .. }));
    }

    #[test]
    fn an_unknown_texture_is_rejected() {
        let mut graph = RenderGraph::new();
        graph.add_pass("ghost", PassKind::Blur { radius: 4 }, &[TextureId(99)], &[]);
        let error = graph.compile().unwrap_err();
        assert!(matches!(error, GraphError::UnknownTexture { .. }));
    }

    #[test]
    fn an_empty_graph_is_rejected() {
        let graph = RenderGraph::new();
        assert_eq!(graph.compile().unwrap_err(), GraphError::Empty);
    }

    #[test]
    fn a_cycle_is_rejected() {
        let mut graph = RenderGraph::new();
        let a = graph.add_texture(desc(64, 64), TextureRole::Transient);
        let b = graph.add_texture(desc(64, 64), TextureRole::Transient);
        graph.add_pass("a", PassKind::Blur { radius: 4 }, &[b], &[a]);
        graph.add_pass("b", PassKind::Blur { radius: 4 }, &[a], &[b]);
        assert_eq!(graph.compile().unwrap_err(), GraphError::Cycle);
    }

    #[test]
    fn the_pass_order_follows_the_data_dependencies() {
        let mut graph = RenderGraph::new();
        let a = graph.add_texture(desc(64, 64), TextureRole::Transient);
        let b = graph.add_texture(desc(64, 64), TextureRole::Transient);
        graph.add_pass("second", PassKind::Blur { radius: 4 }, &[a], &[b]);
        graph.add_pass("first", PassKind::Blur { radius: 4 }, &[], &[a]);
        let compiled = graph.compile().unwrap();
        let names: Vec<&str> = compiled
            .passes
            .iter()
            .map(|pass| pass.name.as_str())
            .collect();
        assert_eq!(names, vec!["first", "second"]);
    }

    #[test]
    fn custom_viewport_and_texture_inspect_passes_compile_cleanly() {
        let mut graph = RenderGraph::new();
        let mesh_rt = graph.add_texture(desc(512, 512), TextureRole::Transient);
        let inspected = graph.add_texture(desc(512, 512), TextureRole::Transient);
        let swapchain = graph.add_texture(desc(1920, 1080), TextureRole::External);
        graph.add_pass(
            "mesh_preview",
            PassKind::CustomViewport {
                viewport_id: 42,
                clear_depth: true,
            },
            &[],
            &[mesh_rt],
        );
        graph.add_pass(
            "inspect_mip0",
            PassKind::TextureInspect {
                channel_mask: 2,
                mip_level: 0,
            },
            &[mesh_rt],
            &[inspected],
        );
        graph.add_pass("present", PassKind::Present, &[inspected], &[swapchain]);
        let compiled = graph.compile().unwrap();
        assert_eq!(compiled.passes.len(), 3);
        assert!(compiled.expiring_after(0).is_empty());
        assert_eq!(compiled.expiring_after(1), vec![mesh_rt]);
        assert_eq!(compiled.expiring_after(2), vec![inspected]);
    }

    #[test]
    fn duplicate_write_in_same_pass_and_unknown_write_texture_are_rejected() {
        let mut dup_graph = RenderGraph::new();
        let a = dup_graph.add_texture(desc(64, 64), TextureRole::Transient);
        dup_graph.add_pass("dup", PassKind::Blur { radius: 2 }, &[], &[a, a]);
        assert!(matches!(
            dup_graph.compile().unwrap_err(),
            GraphError::DoubleWrite { texture, .. } if texture == a
        ));

        let mut unknown_write = RenderGraph::new();
        unknown_write.add_pass("bad_write", PassKind::Composite, &[], &[TextureId(7)]);
        assert!(matches!(
            unknown_write.compile().unwrap_err(),
            GraphError::UnknownTexture { texture, .. } if texture == TextureId(7)
        ));
    }

    #[test]
    fn self_read_write_transient_texture_is_rejected_and_unused_textures_omitted() {
        let mut self_rw = RenderGraph::new();
        let a = self_rw.add_texture(desc(64, 64), TextureRole::Transient);
        self_rw.add_pass("self_rw", PassKind::Blur { radius: 4 }, &[a], &[a]);
        assert!(matches!(
            self_rw.compile().unwrap_err(),
            GraphError::ReadBeforeWrite { texture, .. } if texture == a
        ));

        let mut graph = RenderGraph::new();
        let unused = graph.add_texture(desc(32, 32), TextureRole::Transient);
        let used_a = graph.add_texture(desc(64, 64), TextureRole::Transient);
        let used_b = graph.add_texture(desc(64, 64), TextureRole::External);
        graph.add_pass("produce", PassKind::CopyBackdrop, &[used_b], &[used_a]);
        graph.add_pass("consume", PassKind::Present, &[used_a], &[used_b]);

        let compiled = graph.compile().unwrap();
        assert!(compiled.lifetime(unused).is_none());
        let ids: Vec<TextureId> = compiled.lifetimes.iter().map(|l| l.texture).collect();
        assert_eq!(ids, vec![used_a, used_b]);
        assert_eq!(compiled.passes_for(used_a), vec![0, 1]);
    }

    #[test]
    fn deep_linear_chain_compiles_without_stack_overflow() {
        const CHAIN_LEN: usize = 20_000;
        let mut graph = RenderGraph::new();
        let textures: Vec<TextureId> = (0..CHAIN_LEN)
            .map(|_| graph.add_texture(desc(16, 16), TextureRole::Transient))
            .collect();
        for i in (0..CHAIN_LEN).rev() {
            if i == 0 {
                graph.add_pass("p0", PassKind::Composite, &[], &[textures[0]]);
            } else {
                graph.add_pass(
                    format!("p{i}"),
                    PassKind::Blur { radius: 1 },
                    &[textures[i - 1]],
                    &[textures[i]],
                );
            }
        }
        let compiled = graph.compile().unwrap();
        assert_eq!(compiled.passes.len(), CHAIN_LEN);
        assert_eq!(compiled.passes.first().map(|p| p.name.as_str()), Some("p0"));
        assert_eq!(
            compiled.passes.last().map(|p| p.name.as_str()),
            Some("p19999")
        );
    }
}
