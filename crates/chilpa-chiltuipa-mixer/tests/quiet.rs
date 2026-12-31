//! The part that runs while music plays allocates nothing and takes no lock.
mod common;

use common::{white, STEREO};
use chilpa_chiltuipa_mixer::{Deck, Mixer, Sample};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

/// Counts what this thread asks for or gives back; the other threads of the test program do not disturb it.
struct Counting;

fn count() { let _ = CALLS.try_with(|c| c.set(c.get() + 1)); }

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn playing_allocates_nothing() {
    plays_without_allocating::<f32>();
    plays_without_allocating::<f64>();
}

/// A song alone, a fade with a gain that moves in it, and the next song alone.
fn plays_without_allocating<S: Sample>() {
    let song: Vec<S> = white(1, 400_000).into_iter().map(S::from_f64).collect();
    let mut out = vec![S::SILENCE; 2048];
    let mut mixer = Mixer::new(STEREO).unwrap();
    let before = CALLS.get();
    let (mut a, mut b) = (0, 0);
    for block in 0..150 {
        // The moves a player makes meanwhile are part of it: cue, fade, gains.
        if block == 10 {
            mixer.cue(STEREO, 0.5).unwrap();
            mixer.crossfade(3000, 96_000).unwrap();
        }
        if block == 50 { mixer.set_gain(Deck::A, 0.7).unwrap(); }
        let took = mixer.process(&song[a..], &song[b..], &mut out);
        a += took.a * 2;
        b += took.b * 2;
    }
    let calls = CALLS.get() - before;
    assert_eq!(mixer.live(), Deck::B, "the fade was in it");
    assert_eq!(calls, 0);
    // The counter does count.
    drop(vec![1u8]);
    assert!(CALLS.get() > before);
}

/// Everything the crate is made of. It has no dependency, and names nothing but `core` and itself: `core` has no
/// lock, and the atomics one could be built from are looked for as well. The sine and the few other functions
/// that f64 has from the system's maths library only calculate.
#[test]
fn there_is_nothing_to_wait_on() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let (_, dependencies) = manifest.split_once("[dependencies]").unwrap();
    let (dependencies, _) = dependencies.split_once("[dev-dependencies]").unwrap();
    assert_eq!(dependencies.trim(), "");

    let mut files = 0;
    for entry in std::fs::read_dir(dir.join("src")).unwrap() {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        let code = source.split("#[cfg(test)]").next().unwrap();
        for (n, line) in code.lines().enumerate() {
            let line = line.split("//").next().unwrap();
            for word in ["std::", "alloc::", "extern ", "atomic", "spin_loop", "unsafe ", "asm!"] {
                assert!(!line.contains(word), "{}:{}: {line}", path.display(), n + 1);
            }
        }
        files += 1;
    }
    assert!(files >= 6);
}
