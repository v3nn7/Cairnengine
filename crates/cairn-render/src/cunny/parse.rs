//! Reads the weights out of a CuNNy mpv shader and writes WGSL for the same network.
//!
//! Only the generated, strictly regular statements are accepted. Anything else is an error, so a
//! new file format cannot silently produce a wrong image.
use anyhow::{Context, Result, bail, ensure};
use std::fmt::Write;
use std::path::Path;

/// `r[output] += weights * s[input][y][x]`, with one vector for the luminance input.
struct Term {
    output: usize,
    input: usize,
    offset: [i32; 2],
    weights: Vec<f32>,
}

pub(super) struct Pass {
    terms: Vec<Term>,
    bias: Vec<[f32; 4]>,
    /// Number of four-channel feature maps read and written.
    inputs: usize,
    outputs: usize,
    last: bool,
}

impl Pass {
    /// Feature maps lie next to each other. The last pass writes two by two pixels.
    pub(super) fn grid(&self) -> [u32; 2] {
        if self.last {
            [2, 2]
        } else {
            [self.outputs as u32, 1]
        }
    }
}

pub struct Model {
    pub(super) passes: Vec<Pass>,
}

/// Comma-separated finite numbers between `prefix` and the next closing parenthesis.
fn numbers<'a>(text: &'a str, prefix: &str) -> Option<(Vec<f32>, &'a str)> {
    let (list, rest) = text.strip_prefix(prefix)?.split_once(')')?;
    let values: Vec<f32> = list
        .split(',')
        .map(|v| v.trim().parse().ok().filter(|v: &f32| v.is_finite()))
        .collect::<Option<_>>()?;
    Some((values, rest))
}

impl Model {
    pub fn load(path: &Path) -> Result<Self> {
        let size = std::fs::metadata(path)?.len();
        ensure!(size < 4 << 20, "{} is too large", path.display());
        Self::parse(&std::fs::read_to_string(path)?)
            .with_context(|| format!("{} is not a supported CuNNy model", path.display()))
    }

    pub fn parse(source: &str) -> Result<Self> {
        let blocks: Vec<&str> = source.split("//!DESC ").skip(1).collect();
        ensure!((2..=12).contains(&blocks.len()), "unexpected pass count");
        let count = blocks.len();
        let passes = blocks
            .iter()
            .enumerate()
            .map(|(i, text)| {
                Self::pass(text, i, i + 1 == count).with_context(|| format!("pass {i}"))
            })
            .collect::<Result<Vec<_>>>()?;
        for pair in passes.windows(2) {
            ensure!(pair[0].outputs == pair[1].inputs, "feature counts differ");
        }
        ensure!(passes[count - 1].outputs == 1, "unexpected output size");
        Ok(Self { passes })
    }

    /// `s0_1_2 = G[2][xy.y+1][xy.x+2]` as operand, row, column and feature map.
    fn operand(text: &str, inputs: usize) -> Option<([usize; 3], usize)> {
        let (name, source) = text.strip_prefix('s')?.split_once(" = G[")?;
        let mut name = name.split('_').map(|v| v.parse::<usize>().ok());
        let (input, y, x) = (name.next()??, name.next()??, name.next()??);
        let (map, at) = source.split_once(']')?;
        let map: usize = map.parse().ok()?;
        let valid = at == format!("[xy.y+{y}][xy.x+{x}]") && y < 3 && x < 3;
        (valid && input < inputs && map < inputs).then_some(([input, y, x], map))
    }

    fn pass(text: &str, index: usize, last: bool) -> Result<Pass> {
        // Feature maps must be addressed one whole texel at a time.
        let inputs = text.lines().filter(|l| l.starts_with("#define l")).count();
        ensure!((1..=8).contains(&inputs), "unsupported feature layout");
        for (i, line) in text
            .lines()
            .filter(|l| l.starts_with("#define l"))
            .enumerate()
        {
            ensure!(
                line.starts_with(&format!("#define l{i}(x, y)"))
                    && line.contains(&format!("+ ivec2({i}, 0), 0))")),
                "unsupported feature layout"
            );
        }
        let (_, body) = text.split_once("void hook() {").context("no entry point")?;
        // Operands are reused for other feature maps further down, so follow the program.
        let mut maps = vec![[[None; 3]; 3]; inputs];
        let mut used = std::collections::BTreeSet::new();
        let mut pass = Pass {
            terms: Vec::new(),
            bias: Vec::new(),
            inputs,
            outputs: 0,
            last,
        };
        let mut clamped = 0;
        for line in body.lines().map(str::trim) {
            if line.contains(" = G[") {
                for text in line.split(';').map(str::trim).filter(|t| !t.is_empty()) {
                    let ([input, y, x], map) = Self::operand(text, inputs)
                        .with_context(|| format!("unknown load '{text}'"))?;
                    maps[input][y][x] = Some(map);
                    used.insert((map, y, x));
                }
                continue;
            }
            let Some(rest) = line.strip_prefix('r') else {
                continue;
            };
            let (slot, rest) = rest.split_once(' ').context("malformed statement")?;
            let output: usize = slot.parse().context("malformed register")?;
            ensure!(output < 8, "too many feature maps");
            if output >= pass.outputs {
                pass.outputs = output + 1;
                pass.bias.resize(pass.outputs, [0.; 4]);
            }
            if line.starts_with("r0 = V4(0.0);") {
                continue;
            }
            if rest == format!("= clamp(r{output}, V4(0.0), V4(1.0));") {
                clamped += 1;
                continue;
            }
            let value = rest.strip_prefix("+= ").context("unknown statement")?;
            let (weights, tail) = numbers(value, "V4(")
                .filter(|(w, _)| w.len() == 4)
                .or_else(|| numbers(value, "M4(").filter(|(w, _)| w.len() == 16))
                .context("malformed weights")?;
            if tail == ";" {
                let bias: [f32; 4] = weights.try_into().ok().context("malformed bias")?;
                pass.bias[output] = bias;
                continue;
            }
            let name = tail
                .strip_prefix(" * s")
                .and_then(|t| t.strip_suffix(';'))
                .context("unknown operand")?;
            let parts: Vec<usize> = name
                .split('_')
                .map(|v| v.parse().ok())
                .collect::<Option<_>>()
                .context("unknown operand")?;
            let [input, y, x] = parts[..] else {
                bail!("unknown operand");
            };
            ensure!(input < inputs && x < 3 && y < 3, "operand out of range");
            ensure!(
                (weights.len() == 4) == (index == 0),
                "unexpected weight shape"
            );
            pass.terms.push(Term {
                output,
                input: maps[input][y][x].context("operand used before its load")?,
                offset: [x as i32 - 1, y as i32 - 1],
                weights,
            });
        }
        ensure!(!pass.terms.is_empty(), "no weights");
        ensure!(used.len() == inputs * 9, "a feature map is unused");
        ensure!(
            clamped == if last { 0 } else { pass.outputs },
            "unexpected activation"
        );
        Ok(pass)
    }

    /// Compute shader of one pass. `linear` inputs come from an sRGB texture view.
    pub(super) fn shader(&self, index: usize, linear: bool) -> String {
        let pass = &self.passes[index];
        let mut s = String::from(
            "@group(0) @binding(0) var source:texture_2d<f32>;\n\
             @group(0) @binding(1) var target_map:texture_storage_2d<rgba8unorm,write>;\n",
        );
        if pass.last {
            s.push_str("@group(0) @binding(2) var image:texture_2d<f32>;\n");
        }
        if index == 0 || pass.last {
            s.push_str("fn encoded(c:vec3f)->vec3f {\n");
            s.push_str(if linear {
                "    return select(1.055*pow(max(c,vec3f(0.)),vec3f(1./2.4))-0.055,c*12.92,c<=vec3f(0.0031308));\n}\n"
            } else {
                "    return c;\n}\n"
            });
        }
        let maps = pass.inputs;
        if index == 0 {
            s.push_str(
                "fn at(p:vec2i,last:vec2i,k:i32)->f32 {\n    \
                 return dot(encoded(textureLoad(source,clamp(p,vec2i(0),last),0).rgb),vec3f(0.299,0.587,0.114));\n}\n",
            );
        } else {
            let _ = writeln!(
                s,
                "fn at(p:vec2i,last:vec2i,k:i32)->vec4f {{\n    \
                 return textureLoad(source,clamp(p,vec2i(0),last)*vec2i({maps},1)+vec2i(k,0),0);\n}}"
            );
        }
        if pass.last {
            s.push_str(
                "fn smooth_image(p:vec2i,last:vec2i,o:vec2i)->vec3f {\n    \
                 let side=o*2-1;\n    \
                 let a=encoded(textureLoad(image,p,0).rgb);\n    \
                 let b=encoded(textureLoad(image,clamp(p+vec2i(side.x,0),vec2i(0),last),0).rgb);\n    \
                 let c=encoded(textureLoad(image,clamp(p+vec2i(0,side.y),vec2i(0),last),0).rgb);\n    \
                 let d=encoded(textureLoad(image,clamp(p+side,vec2i(0),last),0).rgb);\n    \
                 return 0.5625*a+0.1875*(b+c)+0.0625*d;\n}\n",
            );
        }
        let _ = writeln!(
            s,
            "@compute @workgroup_size(8,8) fn main(@builtin(global_invocation_id) id:vec3u) {{\n    \
             let size=vec2i(textureDimensions(source))/vec2i({},1);\n    \
             let p=vec2i(id.xy);\n    if any(p>=size) {{return;}}\n    let last=size-1;",
            if index == 0 { 1 } else { maps }
        );
        for (i, b) in pass.bias.iter().enumerate() {
            let _ = writeln!(
                s,
                "    var r{i}=vec4f({:?},{:?},{:?},{:?});",
                b[0], b[1], b[2], b[3]
            );
        }
        let mut loaded = std::collections::BTreeSet::new();
        for t in &pass.terms {
            let [x, y] = t.offset;
            let name = format!("s{}_{}_{}", t.input, y + 1, x + 1);
            if loaded.insert(name.clone()) {
                let _ = writeln!(s, "    let {name}=at(p+vec2i({x},{y}),last,{});", t.input);
            }
            let list: Vec<String> = t.weights.iter().map(|v| format!("{v:?}")).collect();
            let kind = if t.weights.len() == 4 {
                "vec4f"
            } else {
                "mat4x4f"
            };
            let _ = writeln!(s, "    r{}+={kind}({})*{name};", t.output, list.join(","));
        }
        if pass.last {
            // The network predicts luminance detail on top of the smooth enlargement.
            s.push_str(
                "    for(var i=0;i<4;i++){\n        \
                 let o=vec2i(i&1,i>>1u);\n        \
                 let c=smooth_image(p,last,o)+vec3f(r0[i]);\n        \
                 textureStore(target_map,p*2+o,vec4f(saturate(c),1.));\n    }\n",
            );
        } else {
            for i in 0..pass.outputs {
                let _ = writeln!(
                    s,
                    "    textureStore(target_map,p*vec2i({},1)+vec2i({i},0),saturate(r{i}));",
                    pass.outputs
                );
            }
        }
        s.push_str("}\n");
        s
    }
}

#[cfg(test)]
impl Model {
    pub(super) fn silence(&mut self) {
        let last = self.passes.last_mut().expect("parsed model");
        last.terms.iter_mut().for_each(|t| t.weights.fill(0.));
        last.bias.fill([0.; 4]);
    }
}
