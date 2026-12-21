//! READ-ONLY. Runs the arrangement hot-cue scanner on random library tracks
//! and measures how far each cue lands from (a) the user's own hot cues and
//! (b) rekordbox's phrase boundaries, in bars. Runs it twice per track: on
//! energy measured from the audio, and on the old `PWV6` waveform, to compare.
//!
//! `cargo run --release -p rbl-analysis --example auto_cues_check -- <count> [path prefix] [--no-cues]`
#![allow(clippy::pedantic, clippy::print_stdout, clippy::unwrap_used, clippy::expect_used)]

use rbl_analysis::arrangement::{self as arr, ArrangementBeat};

fn main() {
    let mut args = std::env::args().skip(1);
    let count: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(4);
    let rest: Vec<String> = args.collect();
    let need_cues = !rest.iter().any(|a| a == "--no-cues");
    let prefix = rest.iter().find(|a| !a.starts_with("--")).cloned();

    let db = rbl_db::Library::open_installed_read_only().expect("open library");
    let conn = db.connection();
    let share = db.location().share_root.clone();
    // Hand-set cues from an older backup (a copy), before auto cues overwrote pads A-H.
    let reference = std::env::var("REFERENCE_DB").ok().map(|path| {
        let mut location = db.location().clone();
        location.master_db = path.into();
        rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).expect("open reference db")
    });
    let cue_conn = reference.as_ref().map_or(conn, |r| r.connection());
    if count == 0 {
        let mut q = cue_conn.prepare("SELECT Kind > 0, Comment, COUNT(*), COUNT(DISTINCT ContentID) FROM djmdCue WHERE rb_local_deleted = 0 GROUP BY 1, 2 ORDER BY 3 DESC LIMIT 12").unwrap();
        for r in q.query_map([], |r| Ok(format!("{:?} {:?} {:?} {:?}", r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))).unwrap() {
            println!("{}", r.unwrap());
        }
        return;
    }
    let filter = match &prefix {
        Some(p) => format!("AND c.FolderPath LIKE '{}%'", p.replace('\'', "''")),
        None => "AND c.FolderPath NOT LIKE '/Volumes/%'".into(),
    };
    let having = if need_cues { "HAVING (SELECT COUNT(*) FROM djmdCue q WHERE q.ContentID = c.ID AND q.rb_local_deleted = 0 AND q.Kind > 0 AND (q.Comment IS NULL OR q.Comment NOT IN ('Intro','Intro B','Bass','Break','Build','Fake','Fake 2','Drop','Drop B','Drop C','Break 2','Build 2','Drop 2','Drop 2B','Drop 2C','Bridge','Outro','Outro B','Section'))) >= 3" } else { "" };
    let sql = format!(
        "SELECT c.ID, c.Title, c.FolderPath, c.AnalysisDataPath, c.Length, c.BPM FROM djmdContent c \
         WHERE c.rb_local_deleted = 0 AND c.AnalysisDataPath <> '' {filter} GROUP BY c.ID {having} ORDER BY (c.ID * 2654435761) % 1000003 LIMIT {count}"
    );
    let mut stmt = cue_conn.prepare(&sql).unwrap();
    let rows: Vec<(String, String, String, String, i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get(2)?, r.get(3)?, r.get::<_, Option<i64>>(4)?.unwrap_or(0), r.get::<_, Option<i64>>(5)?.unwrap_or(0))))
        .unwrap()
        .filter_map(Result::ok)
        .collect();

    let mut totals = [(0.0_f64, 0_u32); 6];
    let mut exact = [0_u32; 2]; // audio→user, wave→user, audio→phrase, wave→phrase
    let mut intro_off: Vec<(f64, String)> = Vec::new(); // Intro cue minus first sound, in beats
    for (id, title, folder, analysis, length, bpm) in rows {
        let Ok(dat) = rbl_anlz::resolve(&share, &analysis) else { println!("{title}: unsafe analysis path\n"); continue };
        let Ok(anlz) = rbl_anlz::Anlz::read(&dat) else { println!("{title}: no ANLZ\n"); continue };
        let Some(grid) = anlz.beat_grid() else { println!("{title}: no grid\n"); continue };
        let beats: Vec<ArrangementBeat> = grid.iter().map(|b| ArrangementBeat { beat_number: b.beat_number, time_ms: b.time_ms }).collect();
        let downbeats: Vec<u32> = beats.iter().filter(|b| b.beat_number == 1).map(|b| b.time_ms).collect();
        let bar_of = |ms: u32| -> f64 {
            let i = downbeats.partition_point(|&d| d <= ms).max(1) - 1;
            let next = downbeats.get(i + 1).copied().unwrap_or(downbeats[i] + 2_000);
            i as f64 + f64::from(ms.saturating_sub(downbeats[i])) / f64::from(next - downbeats[i]).max(1.0)
        };
        let labelled: Vec<(u32, &str)> = rbl_anlz::Anlz::read(&rbl_anlz::sibling(&dat, "EXT"))
            .ok()
            .and_then(|e| e.song_structure())
            .map(|s| s.phrases.iter().filter_map(|p| grid.get(usize::from(p.beat).saturating_sub(1)).map(|b| (b.time_ms, p.label))).collect())
            .unwrap_or_default();
        let phrases: Vec<u32> = labelled.iter().map(|&(t, _)| t).collect();
        // rekordbox's section a cue should sit at the start of.
        let starts_of = |word: &str| -> Vec<u32> {
            let mut prev = "";
            labelled.iter().filter_map(|&(t, l)| {
                let fresh = l.contains(word) && !prev.contains(word);
                prev = l;
                fresh.then_some(t)
            }).collect()
        };
        let choruses = starts_of("CHORUS");
        let downs: Vec<u32> = [starts_of("DOWN"), starts_of("BRIDGE")].concat();
        let mut user: Vec<u32> = cue_conn
            .prepare("SELECT InMsec FROM djmdCue q WHERE ContentID = ?1 AND rb_local_deleted = 0 AND Kind > 0 AND (q.Comment IS NULL OR q.Comment NOT IN ('Intro','Intro B','Bass','Break','Build','Fake','Fake 2','Drop','Drop B','Drop C','Break 2','Build 2','Drop 2','Drop 2B','Drop 2C','Bridge','Outro','Outro B','Section'))")
            .unwrap()
            .query_map([&id], |r| r.get::<_, i64>(0))
            .unwrap()
            .filter_map(Result::ok)
            .map(|v| v.max(0) as u32)
            .collect();
        user.sort_unstable();

        let started = std::time::Instant::now();
        let Ok(mut stream) = rbl_audio::MonoStream::open(std::path::Path::new(&folder)) else { println!("{title}: cannot decode {folder}\n"); continue };
        let mut bands = arr::AudioBands::new(stream.sample_rate());
        while let Some(chunk) = stream.next_chunk() { bands.push(chunk); }
        let (frames, duration_ms) = bands.finish();
        let decode = started.elapsed();
        let phrase_hints: Vec<arr::ArrangementPhrase> = labelled
            .iter()
            .filter_map(|&(time_ms, label)| {
                arr::PhraseHintKind::from_rekordbox_label(label)
                    .map(|kind| arr::ArrangementPhrase { time_ms, kind })
            })
            .collect();
        let audio = arr::detect_arrangement_cues_with_phrases(&frames, &beats, &phrase_hints, duration_ms, bpm as u32);
        let pure_audio = arr::detect_arrangement_cues(&frames, &beats, duration_ms, bpm as u32);

        let wave_frames = rbl_anlz::Anlz::read(&rbl_anlz::sibling(&dat, "2EX")).ok()
            .and_then(|a| a.waveform(b"PWV6").map(|(_, d)| arr::frames_from_bands(d)))
            .unwrap_or_default();
        let wave = pure_audio;

        if std::env::var("DUMP").is_ok_and(|d| title.contains(&d)) {
            let mean = |f: &[arr::BandFrame], dur: u32, a: u32, b: u32| {
                let n = f.len() as f64;
                let lo = (f64::from(a) / f64::from(dur) * n) as usize;
                let hi = ((f64::from(b) / f64::from(dur) * n) as usize).clamp(lo + 1, f.len());
                let k = (hi - lo) as f32;
                f[lo.min(f.len() - 1)..hi].iter().fold((0.0, 0.0, 0.0), |s, x| (s.0 + x.low / k, s.1 + x.mid / k, s.2 + x.high / k))
            };
            for (i, w) in downbeats.windows(2).enumerate() {
                let a = mean(&frames, duration_ms, w[0], w[1]);
                let v = mean(&wave_frames, (length as u32) * 1_000, w[0], w[1]);
                println!("   bar {i:>3}  audio L{:.2} M{:.2} H{:.2}   wave L{:.2} M{:.2} H{:.2}", a.0, a.1, a.2, v.0, v.1, v.2);
            }
        }
        // First sound: the first 20 ms frame above 5% of the loudest one.
        let peak = frames.iter().map(|f| f.low + f.mid + f.high).fold(0.0_f32, f32::max);
        if let (Some(first), Some(intro)) = (frames.iter().position(|f| f.low + f.mid + f.high > peak * 0.05), audio.first()) {
            let first_ms = (first as u64 * u64::from(duration_ms) / frames.len() as u64) as u32;
            let beat_ms = 6_000_000.0 / (bpm.max(1) as f64);
            let off = (f64::from(intro.position_ms) - f64::from(first_ms)) / beat_ms;
            intro_off.push((off, format!("{title}  (Intro {} ms, first sound {first_ms} ms, downbeats {:?})", intro.position_ms, &downbeats[..downbeats.len().min(3)])));
        }
        let nearest = |ms: u32, set: &[u32]| set.iter().map(|&s| (bar_of(ms) - bar_of(s)).abs()).fold(f64::INFINITY, f64::min);
        println!("== {title}  ({:.1} BPM, decoded in {:.1}s)\n   {folder}", bpm as f64 / 100.0, decode.as_secs_f64());
        println!("   your hot cues (bar): {}", user.iter().map(|&u| format!("{:.1}", bar_of(u))).collect::<Vec<_>>().join(" "));
        println!("   rekordbox phrases: {}", labelled.iter().map(|&(p, l)| format!("{:.0}:{l}", bar_of(p))).collect::<Vec<_>>().join(" "));
        println!("   {:<9} {:>7} {:>9} {:>9} | {:<9} {:>7} {:>9}", "hybrid", "bar", "Δyours", "Δphrase", "pure-aud", "bar", "Δphrase");
        for i in 0..audio.len().max(wave.len()) {
            let a = audio.get(i);
            let w = wave.get(i);
            let fmt = |d: f64| if d.is_finite() { format!("{d:.2}") } else { "-".into() };
            println!(
                "   {:<9} {:>7} {:>9} {:>9} | {:<9} {:>7} {:>9}",
                a.map_or("", |c| c.label.as_str()),
                a.map_or(String::new(), |c| format!("{:.2}", bar_of(c.position_ms))),
                a.map_or(String::new(), |c| fmt(nearest(c.position_ms, &user))),
                a.map_or(String::new(), |c| fmt(nearest(c.position_ms, &phrases))),
                w.map_or("", |c| c.label.as_str()),
                w.map_or(String::new(), |c| format!("{:.2}", bar_of(c.position_ms))),
                w.map_or(String::new(), |c| fmt(nearest(c.position_ms, &phrases))),
            );
        }
        // Each Drop against rekordbox's nearest CHORUS start, each Break against its nearest DOWN start.
        for (slot, cues) in [(4, &audio), (5, &wave)] {
            for c in cues.iter() {
                let set = if c.label.starts_with("Drop") && !c.label.ends_with('B') && !c.label.ends_with('C') { &choruses }
                    else if c.label.starts_with("Break") { &downs } else { continue };
                let d = nearest(c.position_ms, set);
                if d.is_finite() && d <= 16.0 {
                    totals[slot].0 += d;
                    totals[slot].1 += 1;
                    if d < 0.5 { exact[slot - 4] += 1; }
                }
            }
        }
        // Per hand-set hot cue (auto-applied ones are left out): how close the nearest auto cue is.
        for (slot, (cues, set)) in [(&audio, &user), (&wave, &user), (&audio, &phrases), (&wave, &phrases)].into_iter().enumerate() {
            for &target in set.iter() {
                let d = cues.iter().map(|c| (bar_of(c.position_ms) - bar_of(target)).abs()).fold(f64::INFINITY, f64::min);
                if d.is_finite() && d <= 8.0 {
                    totals[slot].0 += d;
                    totals[slot].1 += 1;
                }
            }
        }
        println!();
    }
    let near = intro_off.iter().filter(|(o, _)| o.abs() <= 0.25).count();
    println!("\nIntro cue vs first sound: {near} of {} within a quarter beat", intro_off.len());
    for (o, t) in intro_off.iter().filter(|(o, _)| o.abs() > 0.25) {
        println!("   {o:+.2} beats  {t}");
    }
    let avg = |(s, n): (f64, u32)| if n == 0 { "-".into() } else { format!("{:.2} bars over {n}", s / f64::from(n)) };
    println!("mean distance from each of your hot cues to the nearest auto cue: hybrid {} | pure-audio {}", avg(totals[0]), avg(totals[1]));
    println!("Drops/Breaks vs rekordbox CHORUS/DOWN starts: hybrid {} ({} exact) | pure-audio {} ({} exact)", avg(totals[4]), exact[0], avg(totals[5]), exact[1]);
    println!("mean distance from each rekordbox phrase to the nearest auto cue:  hybrid {} | pure-audio {}", avg(totals[2]), avg(totals[3]));
}
