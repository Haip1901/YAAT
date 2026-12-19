use toolkit_core::fps::*;
#[test]
fn real_dumps() {
    let (Ok(a), Ok(b)) = (std::env::var("YAAT_FT1"), std::env::var("YAAT_FT2")) else { return };
    let d1 = parse_dump(&std::fs::read_to_string(a).unwrap());
    let d2 = parse_dump(&std::fs::read_to_string(b).unwrap());
    println!("display frames {} {}", d1.len(), d2.len());
    let layer = pick_layer(&d1, "com.pubg.krmobile").unwrap();
    println!("layer {layer}");
    let n1: usize = d1.iter().map(|d| d.surfaces.iter().filter(|s| s.layer == layer).count()).sum();
    println!("game frames in dump1 {n1}; span {:.1} ms", d1.last().unwrap().present_ms - d1[0].present_ms);
    let mut m = Merger::new();
    let r1 = m.push(&d1, &layer, 300.0);
    let r2 = m.push(&d2, &layer, 300.0);
    println!("r1 {} r2 {} gap2 {}", r1.frames.len(), r2.frames.len(), r2.gap);
    let mut all = r1.frames.clone();
    all.extend(r2.frames.clone());
    let first = all.first().unwrap().t_ms;
    let last = all.last().unwrap().t_ms;
    println!("t {first:.1} .. {last:.1}");
    let s = window_stats(&all, first, last);
    println!("{s:?}");
    let mut jt = std::collections::BTreeMap::new();
    for f in &all { *jt.entry(f.jank.clone()).or_insert(0) += 1; }
    println!("{jt:?}");
}

/// Real dump matched against itself shifted by whole frames: only the true shift may match.
#[test]
fn real_dump_alignment_is_unique() {
    let Ok(a) = std::env::var("YAAT_FT1") else { return };
    let d = parse_dump(&std::fs::read_to_string(a).unwrap());
    let layer = pick_layer(&d, "com.pubg.krmobile").unwrap();
    for cut in [10usize, 25, 40] {
        // second dump = frames from `cut` on, rebased to its first frame
        let base = d[cut].present_ms;
        let d2: Vec<DisplayFrame> = d[cut..].iter().map(|f| DisplayFrame {
            start_ms: f.start_ms.map(|v| v - base), end_ms: f.end_ms.map(|v| v - base), present_ms: f.present_ms - base,
            surfaces: f.surfaces.clone().into_iter().map(|mut s| { s.present_ms = s.present_ms.map(|p| p - base); s }).collect(),
        }).collect();
        let mut m = Merger::new();
        let r1 = m.push(&d[..cut + 20], &layer, 300.0);
        let r2 = m.push(&d2, &layer, 300.0);
        println!("cut {cut}: first {} then {} new game frames, gap {}", r1.frames.len(), r2.frames.len(), r2.gap);
        assert!(!r2.gap, "real data must stitch");
    }
}
