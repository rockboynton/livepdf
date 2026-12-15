//! Link annotations: read from the PDF on the worker thread.

use std::collections::HashMap;

use hayro::hayro_syntax::{
    Pdf,
    object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect, String as PdfString},
    page::Page,
};

#[derive(Clone, Debug)]
pub enum Target {
    Uri(String),
    /// Page index and distance from the top of the page, in points.
    Page(usize, f32),
}

#[derive(Clone, Debug)]
pub struct Link {
    /// x0, y0, x1, y1 in points, with the origin at the top left of the page.
    pub rect: [f32; 4],
    pub target: Target,
}

struct Ctx<'a> {
    pdf: &'a Pdf,
    ids: HashMap<ObjectIdentifier, usize>,
    heights: Vec<f32>,
    named: HashMap<Vec<u8>, Target>,
}

pub fn extract(pdf: &Pdf, pages: &[Page<'_>]) -> Vec<Vec<Link>> {
    let mut ctx = Ctx {
        pdf,
        ids: pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| Some((p.raw().obj_id()?, i)))
            .collect(),
        heights: pages.iter().map(|p| p.render_dimensions().1).collect(),
        named: HashMap::new(),
    };
    ctx.named = named_dests(&ctx);

    pages
        .iter()
        .enumerate()
        .map(|(i, page)| {
            let Some(annots) = page.raw().get::<Array>("Annots") else { return Vec::new() };
            annots.iter::<Dict>().filter_map(|a| link(&a, ctx.heights[i], &ctx)).collect()
        })
        .collect()
}

fn link(annot: &Dict, height: f32, ctx: &Ctx) -> Option<Link> {
    if annot.get::<Name>("Subtype")?.as_str() != "Link" {
        return None;
    }
    let r = annot.get::<Rect>("Rect")?;
    let rect = [
        r.x0.min(r.x1) as f32,
        height - r.y0.max(r.y1) as f32,
        r.x0.max(r.x1) as f32,
        height - r.y0.min(r.y1) as f32,
    ];
    let target = match annot.get::<Dict>("A") {
        Some(action) => match action.get::<Name>("S")?.as_str() {
            "URI" => Target::Uri(
                String::from_utf8_lossy(action.get::<PdfString>("URI")?.as_bytes()).into_owned(),
            ),
            "GoTo" => dest(action.get::<Object>("D")?, ctx)?,
            _ => return None,
        },
        None => dest(annot.get::<Object>("Dest")?, ctx)?,
    };
    Some(Link { rect, target })
}

fn dest(obj: Object, ctx: &Ctx) -> Option<Target> {
    match obj {
        Object::String(s) => ctx.named.get(s.as_bytes()).cloned(),
        Object::Name(n) => ctx.named.get(n.as_str().as_bytes()).cloned(),
        Object::Array(a) => explicit_dest(&a, ctx),
        Object::Dict(d) => explicit_dest(&d.get::<Array>("D")?, ctx),
        _ => None,
    }
}

/// `[page /XYZ left top zoom]`, `[page /FitH top]` and similar.
fn explicit_dest(arr: &Array, ctx: &Ctx) -> Option<Target> {
    let mut it = arr.raw_iter();
    let MaybeRef::Ref(page_ref) = it.next()? else { return None };
    let page = *ctx.ids.get(&page_ref.into())?;
    let kind = match it.next() {
        Some(MaybeRef::NotRef(Object::Name(n))) => n.as_str().to_owned(),
        _ => String::new(),
    };
    let mut number = || match it.next() {
        Some(MaybeRef::NotRef(Object::Number(n))) => Some(n.as_f32()),
        _ => None,
    };
    let top = match kind.as_str() {
        "XYZ" => {
            number();
            number()
        }
        "FitH" | "FitBH" => number(),
        _ => None,
    };
    let y = top.map_or(0.0, |t| (ctx.heights[page] - t).max(0.0));
    Some(Target::Page(page, y))
}

fn named_dests(ctx: &Ctx) -> HashMap<Vec<u8>, Target> {
    let mut out = HashMap::new();
    let xref = ctx.pdf.xref();
    if let Some(tree) = xref
        .get::<Dict>(xref.root_id())
        .and_then(|root| root.get::<Dict>("Names"))
        .and_then(|names| names.get::<Dict>("Dests"))
    {
        walk(&tree, ctx, &mut out, 0);
    }
    out
}

fn walk(node: &Dict, ctx: &Ctx, out: &mut HashMap<Vec<u8>, Target>, depth: u32) {
    if depth > 8 {
        return;
    }
    if let Some(names) = node.get::<Array>("Names") {
        let mut it = names.raw_iter();
        while let (Some(key), Some(value)) = (it.next(), it.next()) {
            let MaybeRef::NotRef(Object::String(key)) = key else { continue };
            let value = match value {
                MaybeRef::Ref(r) => ctx.pdf.xref().get::<Object>(r.into()),
                MaybeRef::NotRef(o) => Some(o),
            };
            let target = match value {
                Some(Object::Array(a)) => explicit_dest(&a, ctx),
                Some(Object::Dict(d)) => d.get::<Array>("D").and_then(|a| explicit_dest(&a, ctx)),
                _ => None,
            };
            if let Some(t) = target {
                out.insert(key.as_bytes().to_vec(), t);
            }
        }
    }
    if let Some(kids) = node.get::<Array>("Kids") {
        for kid in kids.iter::<Dict>() {
            walk(&kid, ctx, out, depth + 1);
        }
    }
}

#[derive(Clone, Debug)]
pub struct OutlineItem {
    pub title: String,
    pub depth: u8,
    pub target: Option<Target>,
}

/// The document outline (bookmarks), flattened in reading order.
pub fn outline(pdf: &Pdf, pages: &[Page<'_>]) -> Vec<OutlineItem> {
    let ctx = Ctx {
        pdf,
        ids: pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| Some((p.raw().obj_id()?, i)))
            .collect(),
        heights: pages.iter().map(|p| p.render_dimensions().1).collect(),
        named: HashMap::new(),
    };
    let named = named_dests(&ctx);
    let ctx = Ctx { named, ..ctx };
    let xref = pdf.xref();
    let mut out = Vec::new();
    if let Some(first) = xref
        .get::<Dict>(xref.root_id())
        .and_then(|root| root.get::<Dict>("Outlines"))
        .and_then(|outlines| outlines.get::<Dict>("First"))
    {
        walk_outline(first, 0, &ctx, &mut out);
    }
    out
}

fn walk_outline(first: Dict, depth: u8, ctx: &Ctx, out: &mut Vec<OutlineItem>) {
    let mut item = Some(first);
    while let Some(node) = item {
        if out.len() >= 5000 {
            return;
        }
        let title = node
            .get::<PdfString>("Title")
            .map(|t| decode_text(t.as_bytes()))
            .unwrap_or_default();
        let target = match node.get::<Dict>("A") {
            Some(action) => action.get::<Object>("D").and_then(|d| dest(d, ctx)),
            None => node.get::<Object>("Dest").and_then(|d| dest(d, ctx)),
        };
        out.push(OutlineItem { title, depth, target });
        if depth < 8 {
            if let Some(child) = node.get::<Dict>("First") {
                walk_outline(child, depth + 1, ctx, out);
            }
        }
        item = node.get::<Dict>("Next");
    }
}

/// PDF text strings are UTF-16BE with a byte order mark, or PDFDocEncoding.
fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    } else if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(rest).into_owned()
    } else {
        bytes.iter().map(|&b| char::from(b)).collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn extracts_links_from_typst_pdf() {
        let Some(path) = std::env::var_os("LIVEPDF_TEST_PDF") else { return };
        let pdf = super::Pdf::new(std::fs::read(path).unwrap()).unwrap();
        let links = super::extract(&pdf, &pdf.pages()[..]);
        let total: usize = links.iter().map(Vec::len).sum();
        let pages = links.iter().flatten().filter(|l| matches!(l.target, super::Target::Page(..))).count();
        let uris = total - pages;
        eprintln!("links: {total} (page {pages}, uri {uris}); first: {:?}", links[0].first());
        assert!(total > 0);
        let outline = super::outline(&pdf, &pdf.pages()[..]);
        eprintln!("outline: {} items; {:?}", outline.len(), outline.iter().take(4).map(|o| (o.depth, o.title.as_str(), o.target.clone())).collect::<Vec<_>>());
        assert!(!outline.is_empty() && outline.iter().all(|o| o.target.is_some()));
    }
}
