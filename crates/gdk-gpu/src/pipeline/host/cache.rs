//! Pointer-free graphics descriptions for startup pipeline replay.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedState {
    words: Vec<u32>,
    inputs: Vec<(Vec<u8>, [u32; 6])>,
}

macro_rules! state_words {
    ($mode:ident, $s:ident, $w:ident) => {{
        word!($mode, $s, $w, blend.AlphaToCoverageEnable, bool);
        word!($mode, $s, $w, blend.IndependentBlendEnable, bool);
        for i in 0..8 {
            word!($mode, $s, $w, blend.RenderTarget[i].BlendEnable, bool);
            word!($mode, $s, $w, blend.RenderTarget[i].LogicOpEnable, bool);
            word!($mode, $s, $w, blend.RenderTarget[i].SrcBlend, D3D12_BLEND);
            word!($mode, $s, $w, blend.RenderTarget[i].DestBlend, D3D12_BLEND);
            word!($mode, $s, $w, blend.RenderTarget[i].BlendOp, D3D12_BLEND_OP);
            word!(
                $mode,
                $s,
                $w,
                blend.RenderTarget[i].SrcBlendAlpha,
                D3D12_BLEND
            );
            word!(
                $mode,
                $s,
                $w,
                blend.RenderTarget[i].DestBlendAlpha,
                D3D12_BLEND
            );
            word!(
                $mode,
                $s,
                $w,
                blend.RenderTarget[i].BlendOpAlpha,
                D3D12_BLEND_OP
            );
            word!($mode, $s, $w, blend.RenderTarget[i].LogicOp, D3D12_LOGIC_OP);
            word!(
                $mode,
                $s,
                $w,
                blend.RenderTarget[i].RenderTargetWriteMask,
                u8
            );
        }
        word!($mode, $s, $w, sample_mask, u32);
        word!($mode, $s, $w, rasterizer.FillMode, D3D12_FILL_MODE);
        word!($mode, $s, $w, rasterizer.CullMode, D3D12_CULL_MODE);
        word!($mode, $s, $w, rasterizer.FrontCounterClockwise, bool);
        word!($mode, $s, $w, rasterizer.DepthBias, i32);
        word!($mode, $s, $w, rasterizer.DepthBiasClamp, f32);
        word!($mode, $s, $w, rasterizer.SlopeScaledDepthBias, f32);
        word!($mode, $s, $w, rasterizer.DepthClipEnable, bool);
        word!($mode, $s, $w, rasterizer.MultisampleEnable, bool);
        word!($mode, $s, $w, rasterizer.AntialiasedLineEnable, bool);
        word!($mode, $s, $w, rasterizer.ForcedSampleCount, u32);
        word!(
            $mode,
            $s,
            $w,
            rasterizer.ConservativeRaster,
            D3D12_CONSERVATIVE_RASTERIZATION_MODE
        );
        word!($mode, $s, $w, depth.DepthEnable, bool);
        word!($mode, $s, $w, depth.DepthWriteMask, D3D12_DEPTH_WRITE_MASK);
        word!($mode, $s, $w, depth.DepthFunc, D3D12_COMPARISON_FUNC);
        word!($mode, $s, $w, depth.StencilEnable, bool);
        word!($mode, $s, $w, depth.StencilReadMask, u8);
        word!($mode, $s, $w, depth.StencilWriteMask, u8);
        word!(
            $mode,
            $s,
            $w,
            depth.FrontFace.StencilFailOp,
            D3D12_STENCIL_OP
        );
        word!(
            $mode,
            $s,
            $w,
            depth.FrontFace.StencilDepthFailOp,
            D3D12_STENCIL_OP
        );
        word!(
            $mode,
            $s,
            $w,
            depth.FrontFace.StencilPassOp,
            D3D12_STENCIL_OP
        );
        word!(
            $mode,
            $s,
            $w,
            depth.FrontFace.StencilFunc,
            D3D12_COMPARISON_FUNC
        );
        word!(
            $mode,
            $s,
            $w,
            depth.BackFace.StencilFailOp,
            D3D12_STENCIL_OP
        );
        word!(
            $mode,
            $s,
            $w,
            depth.BackFace.StencilDepthFailOp,
            D3D12_STENCIL_OP
        );
        word!(
            $mode,
            $s,
            $w,
            depth.BackFace.StencilPassOp,
            D3D12_STENCIL_OP
        );
        word!(
            $mode,
            $s,
            $w,
            depth.BackFace.StencilFunc,
            D3D12_COMPARISON_FUNC
        );
        word!($mode, $s, $w, depth_bounds, rustbool);
        word!($mode, $s, $w, strip_cut, D3D12_INDEX_BUFFER_STRIP_CUT_VALUE);
        word!($mode, $s, $w, topology, D3D12_PRIMITIVE_TOPOLOGY_TYPE);
        word!($mode, $s, $w, targets.NumRenderTargets, u32);
        word!($mode, $s, $w, targets.RTFormats[0], DXGI_FORMAT);
        word!($mode, $s, $w, targets.RTFormats[1], DXGI_FORMAT);
        word!($mode, $s, $w, targets.RTFormats[2], DXGI_FORMAT);
        word!($mode, $s, $w, targets.RTFormats[3], DXGI_FORMAT);
        word!($mode, $s, $w, targets.RTFormats[4], DXGI_FORMAT);
        word!($mode, $s, $w, targets.RTFormats[5], DXGI_FORMAT);
        word!($mode, $s, $w, targets.RTFormats[6], DXGI_FORMAT);
        word!($mode, $s, $w, targets.RTFormats[7], DXGI_FORMAT);
        word!($mode, $s, $w, depth_format, DXGI_FORMAT);
        word!($mode, $s, $w, samples.Count, u32);
        word!($mode, $s, $w, samples.Quality, u32);
    }};
}
macro_rules! word {
    (save, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, bool) => { $w.push($s.$($field $( [ $idx ] )?).+.0 as u32) };
    (save, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, rustbool) => { $w.push(u32::from($s.$($field $( [ $idx ] )?).+)) };
    (save, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, f32) => { $w.push($s.$($field $( [ $idx ] )?).+.to_bits()) };
    (save, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, u32) => { $w.push($s.$($field $( [ $idx ] )?).+) };
    (save, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, u8) => { $w.push(u32::from($s.$($field $( [ $idx ] )?).+)) };
    (save, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, i32) => { $w.push($s.$($field $( [ $idx ] )?).+ as u32) };
    (save, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, $kind:ident) => { $w.push($s.$($field $( [ $idx ] )?).+.0 as u32) };
    (load, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, bool) => { $s.$($field $( [ $idx ] )?).+ .0 = *$w.next()? as i32 };
    (load, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, rustbool) => { $s.$($field $( [ $idx ] )?).+ = *$w.next()? != 0 };
    (load, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, f32) => { $s.$($field $( [ $idx ] )?).+ = f32::from_bits(*$w.next()?) };
    (load, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, u32) => { $s.$($field $( [ $idx ] )?).+ = *$w.next()? };
    (load, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, u8) => { $s.$($field $( [ $idx ] )?).+ = (*$w.next()?).try_into().ok()? };
    (load, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, i32) => { $s.$($field $( [ $idx ] )?).+ = *$w.next()? as i32 };
    (load, $s:ident, $w:ident, $($field:ident $( [ $idx:expr ] )?).+, $kind:ident) => { $s.$($field $( [ $idx ] )?).+ = $kind(*$w.next()? as i32) };
}

impl GraphicsState {
    pub(crate) fn saved(&self) -> SavedState {
        let s = self;
        let mut words = Vec::new();
        state_words!(save, s, words);
        let inputs = self
            .inputs
            .iter()
            .zip(&self.names)
            .map(|(e, name)| {
                (
                    name.as_bytes().to_vec(),
                    [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ],
                )
            })
            .collect();
        SavedState { words, inputs }
    }
}
impl SavedState {
    pub(crate) fn restore(self) -> Option<Box<GraphicsState>> {
        let mut s = GraphicsState::default();
        let mut words = self.words.iter();
        state_words!(load, s, words);
        if words.next().is_some() || s.targets.NumRenderTargets > 8 || self.inputs.len() > 32 {
            return None;
        }
        s.names = self
            .inputs
            .iter()
            .map(|(n, _)| CString::new(n.as_slice()).ok())
            .collect::<Option<_>>()?;
        s.inputs = self
            .inputs
            .iter()
            .zip(&s.names)
            .map(|((_, e), name)| D3D12_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(name.as_ptr().cast()),
                SemanticIndex: e[0],
                Format: DXGI_FORMAT(e[1] as i32),
                InputSlot: e[2],
                AlignedByteOffset: e[3],
                InputSlotClass: D3D12_INPUT_CLASSIFICATION(e[4] as i32),
                InstanceDataStepRate: e[5],
            })
            .collect();
        Some(Box::new(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graphics_cache_restores_owned_names_and_all_state() {
        let mut g = GraphicsState {
            depth_bounds: true,
            topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE(3),
            ..Default::default()
        };
        g.blend.AlphaToCoverageEnable.0 = -1;
        g.rasterizer.DepthBias = -7;
        g.rasterizer.SlopeScaledDepthBias = 1.25;
        g.blend.RenderTarget[3].BlendEnable = true.into();
        g.names.push(CString::new("TEXCOORD").unwrap());
        g.inputs.push(D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(g.names[0].as_ptr().cast()),
            SemanticIndex: 2,
            Format: DXGI_FORMAT(16),
            ..Default::default()
        });
        let before = g.describe();
        let saved = toml::to_string(&g.saved()).unwrap();
        drop(g);
        let restored: SavedState = toml::from_str(&saved).unwrap();
        assert_eq!(restored.restore().unwrap().describe(), before);
        let mut invalid = GraphicsState::default().saved();
        invalid.words.pop();
        assert!(invalid.restore().is_none());
    }
}
