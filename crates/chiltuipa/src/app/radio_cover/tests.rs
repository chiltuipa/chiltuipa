use super::*;

fn temp_png(dir: &Path, name: &str) -> String {
    let path = dir.join(name);
    image::RgbImage::from_pixel(16, 16, image::Rgb([40, 120, 200]))
        .save(&path)
        .unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn late_answer_never_lands_on_next_song_and_misses_are_remembered() {
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-late-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cover_a = temp_png(&dir, "a.png");

    let mut rp = RadioPictures::default();
    let url = "https://jazz.example/live";
    let w1 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let (key_a, gen_a, song_a) = w1.library.unwrap();

    // Song changes before song A's answer arrives.
    let w2 = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
    assert!(w2.library.is_some());

    // Late answer for song A arrives now: must NOT land on song B!
    rp.sender()
        .send(Answer::Library {
            key: key_a,
            gen: gen_a,
            song_key: song_key_of(&song_a),
            found: LibraryMatch {
                cover: Some(cover_a.clone()),
                album_id: 1,
                album: "Kind of Blue".into(),
                album_certain: true,
                artist_exact_name: None,
                ..Default::default()
            },
        })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    assert!(!res.changed, "late reply must not change current song");
    let shown_b = rp.shown();
    assert_eq!(shown_b.slot, PictureSlot::Radio);
    assert_eq!(shown_b.path, "");
    assert_eq!(shown_b.album, "");

    // Complete song B as a miss (no library cover, no online cover, no photo).
    let (key_b, gen_b, song_b) = w2.library.unwrap();
    rp.sender()
        .send(Answer::Library {
            key: key_b.clone(),
            gen: gen_b,
            song_key: song_key_of(&song_b),
            found: LibraryMatch::default(),
        })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    assert!(res.changed);
    assert!(res.online_cover.is_some(), "should ask for online cover first on library miss");
    assert!(res.portrait.is_none());
    rp.sender()
        .send(Answer::OnlineCover {
            key: key_b.clone(),
            gen: gen_b,
            song_key: song_key_of(&song_b),
            outcome: radio::OnlineCoverOutcome::Miss,
        })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    assert!(res.portrait.is_some(), "should ask for portrait once on online cover miss");
    rp.sender()
        .send(Answer::Portrait {
            key: key_b,
            gen: gen_b,
            song_key: song_key_of(&song_b),
            path: None,
        })
        .unwrap();
    rp.collect(|_| LibraryExtras::default());

    // Observing song B again must NOT ask library, online cover, or portrait again.
    let again = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
    assert!(again.library.is_none());
    assert!(again.online_cover.is_none());
    assert!(again.portrait.is_none());

    // Switching away and back to song B still remembers the miss.
    let _ = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let back = rp.observe(url, "Jazz FM", "", "John Coltrane - Giant Steps", false, true);
    assert!(back.library.is_none());
    assert!(back.online_cover.is_none());
    assert!(back.portrait.is_none());

    // Returning to song A shows the cached cover and album+year without asking.
    let back_a = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    assert!(back_a.library.is_none());
    assert_eq!(rp.shown().path, cover_a);

    // If the library had matched multiple years for one title, `extras.album_certain` clears it.
    rp.sender()
        .send(Answer::Library {
            key: back_a.library.map(|(k, _, _)| k).unwrap_or(LookupKey { station_url: url.into(), stream_title: "Miles Davis - So What".into() }),
            gen: rp.current_gen(),
            song_key: song_key_of(&song_a),
            found: LibraryMatch {
                cover: Some(cover_a.clone()),
                album_id: 1,
                album_ids: vec![1, 2],
                album: "Kind of Blue".into(),
                album_certain: true,
                artist_exact_name: None,
            },
        })
        .unwrap();
    rp.collect(|_| LibraryExtras { standin_cover: None, album_certain: true, year: Some(1959), artist_photo: None });
    assert_eq!(rp.shown().album, "Kind of Blue · 1959");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn non_song_announcements_show_only_radio_and_skip_lookups() {
    let mut rp = RadioPictures::default();
    let url = "https://jazz.example/live";
    // Pretend we have a cached logo.
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-ad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let logo = temp_png(&dir, "logo.png");
    let logo_url = "https://jazz.example/logo.png";
    rp.sender().send(Answer::Logo { logo_url: logo_url.into(), path: Some(logo.clone()) }).unwrap();
    rp.collect(|_| LibraryExtras::default());

    for ad in ["Advertisement - Buy Now", "News - Top of the Hour", "Jingle - Jazz FM", "Jazz FM - Commercial Break"] {
        let work = rp.observe(url, "Jazz FM", logo_url, ad, false, true);
        assert!(work.library.is_none(), "{ad}");
        assert!(work.portrait.is_none(), "{ad}");
        assert_eq!(rp.available_slots(), [PictureSlot::Radio], "{ad}");
        assert_eq!(rp.shown().path, "", "{ad}");
        assert_eq!(rp.shown().album, "", "{ad}");
    }

    // Empty announcement (no song title) falls back to station logo when available.
    let _ = rp.observe(url, "Jazz FM", logo_url, "", false, true);
    assert_eq!(rp.available_slots(), [PictureSlot::Logo, PictureSlot::Radio]);
    assert_eq!(rp.shown().path, logo);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cycles_through_cover_artist_logo_and_radio_in_order() {
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-cycle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cover = temp_png(&dir, "cover.png");
    let artist = temp_png(&dir, "artist.png");
    let logo = temp_png(&dir, "logo.png");
    let url = "https://jazz.example/live";
    let logo_url = "https://jazz.example/logo.png";

    let mut rp = RadioPictures::default();
    let w = rp.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
    let (key, gen, song) = w.library.unwrap();
    rp.sender()
        .send(Answer::Library {
            key: key.clone(),
            gen,
            song_key: song_key_of(&song),
            found: LibraryMatch { cover: Some(cover.clone()), album_id: 1, album: "Kind of Blue".into(), album_certain: true, ..Default::default() },
        })
        .unwrap();
    rp.sender()
        .send(Answer::Portrait { key, gen, song_key: song_key_of(&song), path: Some(artist.clone()) })
        .unwrap();
    rp.sender()
        .send(Answer::Logo { logo_url: logo_url.into(), path: Some(logo.clone()) })
        .unwrap();
    rp.collect(|_| LibraryExtras { standin_cover: None, album_certain: true, year: Some(1959), artist_photo: None });

    assert_eq!(
        rp.available_slots(),
        [PictureSlot::Cover, PictureSlot::Artist, PictureSlot::Logo, PictureSlot::Radio]
    );
    assert_eq!(rp.shown().slot, PictureSlot::Cover);
    assert_eq!(rp.shown().path, cover);

    assert_eq!(rp.step(1), (4, PictureSlot::Artist));
    assert_eq!(rp.shown().path, artist);
    assert_eq!(rp.step(1), (4, PictureSlot::Logo));
    assert_eq!(rp.shown().path, logo);
    assert_eq!(rp.step(1), (4, PictureSlot::Radio));
    assert_eq!(rp.shown().path, "");
    assert_eq!(rp.step(1), (4, PictureSlot::Cover));
    assert_eq!(rp.step(-1), (4, PictureSlot::Radio));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn offline_or_online_off_never_requests_portrait_or_logo() {
    let mut rp = RadioPictures::default();
    let url = "https://jazz.example/live";
    let logo_url = "https://jazz.example/logo.png";

    let w = rp.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, false);
    assert!(w.library.is_some(), "local library check still runs offline");
    assert!(w.online_cover.is_none(), "online cover must not be requested offline");
    assert!(w.logo.is_none(), "logo must not be requested offline");
    let (key, gen, song) = w.library.unwrap();
    rp.sender()
        .send(Answer::Library { key, gen, song_key: song_key_of(&song), found: LibraryMatch::default() })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    assert!(res.online_cover.is_none(), "online cover must not be requested offline");
    assert!(res.portrait.is_none(), "portrait must not be requested offline");

    // When online turns back on, the song was NOT permanently marked missed.
    let w2 = rp.observe(url, "Jazz FM", logo_url, "Miles Davis - So What", false, true);
    assert!(w2.online_cover.is_some());
    assert!(w2.logo.is_some());
}

#[test]
fn store_logo_accepts_png_rejects_svg_and_trims_oldest() {
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-logo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut png = Vec::new();
    image::RgbImage::from_pixel(8, 8, image::Rgb([10, 200, 30]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    assert!(store_logo_in(&dir, "https://a.example/logo.svg", b"<svg/>").is_none());
    assert!(store_logo_in(&dir, "https://a.example/bad.png", b"not an image").is_none());
    let saved = store_logo_in(&dir, "https://a.example/logo.png", &png).expect("valid png");
    let saved2 = store_logo_in(&dir, "https://b.example/logo.png", &png).expect("valid png");
    assert!(Path::new(&saved).is_file() && Path::new(&saved2).is_file());
    // Set explicit timestamps so trimming never depends on clock granularity.
    let older = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    let newer = older + std::time::Duration::from_secs(60);
    std::fs::File::options().write(true).open(&saved).unwrap().set_modified(older).unwrap();
    std::fs::File::options().write(true).open(&saved2).unwrap().set_modified(newer).unwrap();
    trim_logo_dir(&dir, 1, MAX_LOGO_CACHE_BYTES);
    assert!(!Path::new(&saved).exists() && Path::new(&saved2).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn format_album_year_formats_certain_values_only() {
    assert_eq!(format_album_year("Kind of Blue", Some(1959)), "Kind of Blue · 1959");
    assert_eq!(format_album_year("Kind of Blue", None), "Kind of Blue");
    assert_eq!(format_album_year("", Some(1959)), "1959");
    assert_eq!(format_album_year("Kind of Blue", Some(0)), "Kind of Blue");
    assert_eq!(format_album_year("", None), "");
}

#[test]
fn cancelled_portrait_request_is_retried_when_song_returns() {
    let mut rp = RadioPictures::default();
    let url = "https://jazz.example/live";

    let w1 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let (k1, g1, s1) = w1.library.unwrap();
    rp.sender()
        .send(Answer::Library {
            key: k1,
            gen: g1,
            song_key: song_key_of(&s1),
            found: LibraryMatch::default(),
        })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    let (ck1, cg1, cs1) = res.online_cover.expect("first observation starts online cover request");
    rp.sender()
        .send(Answer::OnlineCover {
            key: ck1,
            gen: cg1,
            song_key: song_key_of(&cs1),
            outcome: radio::OnlineCoverOutcome::Miss,
        })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    let (pk1, pg1, ps1) = res.portrait.expect("online cover miss starts portrait request");

    // Announcement changes before Answer::Portrait arrives (cancels in-flight request).
    let _ = rp.observe(url, "Jazz FM", "", "Jazz FM", false, true);

    // Song returns: must ask for portrait again because the earlier request was cancelled unanswered.
    let back = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let (pk2, pg2, ps2) = back.portrait.expect("cancelled portrait request must not be remembered as a miss");

    // When the queue rejects the request (returns None), it also must not be remembered as a miss.
    rp.spawn_portrait_with(pk2, pg2, ps2, |_, _| None);
    let _ = rp.observe(url, "Jazz FM", "", "Jazz FM", false, true);
    let back2 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    assert!(back2.portrait.is_some(), "unaccepted portrait request (queue full) must be retried");
    let _ = (pk1, pg1, ps1);
}

#[test]
fn station_name_as_artist_never_requests_online_portrait() {
    let mut rp = RadioPictures::default();
    let url = "https://jazz.example/live";

    let w = rp.observe(url, "Jazz FM", "", "Jazz FM - Smooth sounds all night", false, true);
    if let Some((k, g, s)) = w.library {
        rp.sender()
            .send(Answer::Library {
                key: k,
                gen: g,
                song_key: song_key_of(&s),
                found: LibraryMatch::default(),
            })
            .unwrap();
        let res = rp.collect(|_| LibraryExtras::default());
        assert!(res.online_cover.is_none(), "station name must never be sent to MusicBrainz");
        assert!(res.portrait.is_none(), "station name must never be sent as an artist to MusicBrainz");
    }
    assert!(w.online_cover.is_none());
    assert!(w.portrait.is_none());
    let again = rp.observe(url, "Jazz FM", "", "Jazz FM - Smooth sounds all night", false, true);
    assert!(again.online_cover.is_none());
    assert!(again.portrait.is_none());
}

#[test]
fn programme_name_falls_through_to_cached_logo() {
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-prog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let logo = temp_png(&dir, "logo.png");
    let url = "https://jazz.example/live";
    let logo_url = "https://jazz.example/logo.png";

    let mut rp = RadioPictures::default();
    rp.sender().send(Answer::Logo { logo_url: logo_url.into(), path: Some(logo.clone()) }).unwrap();
    rp.collect(|_| LibraryExtras::default());

    let w = rp.observe(url, "Jazz FM", logo_url, "Morning Show with Anna", false, true);
    assert!(w.library.is_none());
    assert!(w.portrait.is_none());
    assert_eq!(rp.available_slots(), [PictureSlot::Logo, PictureSlot::Radio]);
    assert_eq!(rp.shown().path, logo);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn store_logo_uses_sha256_cache_filename() {
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-sha-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut png = Vec::new();
    image::RgbImage::from_pixel(8, 8, image::Rgb([10, 200, 30]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let logo_url = "https://cdn.example/station/logo.png";
    let saved = store_logo_in(&dir, logo_url, &png).expect("saved");
    let stem = Path::new(&saved).file_stem().unwrap().to_str().unwrap();
    assert_eq!(stem.len(), 64);
    assert!(stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(stem, logo_cache_stem(logo_url));
    assert_eq!(existing_image_in(&dir, logo_url).as_deref(), Some(Path::new(&saved)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resolve_certain_year_rejects_conflicting_years_for_same_title() {
    assert_eq!(resolve_certain_year(true, 1, &[1], |_| Some(1959)), (true, Some(1959)));
    assert_eq!(resolve_certain_year(true, 1, &[1, 2], |_| Some(1959)), (true, Some(1959)));
    assert_eq!(
        resolve_certain_year(true, 1, &[1, 2], |id| if id == 1 { Some(1995) } else { Some(2005) }),
        (false, None)
    );
    assert_eq!(resolve_certain_year(false, 1, &[1], |_| Some(1959)), (false, None));
}

#[test]
fn online_cover_keeps_album_and_picture_from_same_source() {
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-same-src-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let online_cover = temp_png(&dir, "studio.png");
    let url = "https://jazz.example/live";

    let mut rp = RadioPictures::default();
    let w = rp.observe(url, "Jazz FM", "", "Artist - Song", false, true);
    let (key, gen, song) = w.library.unwrap();
    rp.sender()
        .send(Answer::Library {
            key: key.clone(),
            gen,
            song_key: song_key_of(&song),
            found: LibraryMatch {
                cover: None,
                album_id: 1,
                album: "Best of Artist".into(),
                album_certain: true,
                ..Default::default()
            },
        })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras {
        standin_cover: None,
        album_certain: true,
        year: Some(2001),
        artist_photo: None,
    });
    assert!(res.online_cover.is_some());

    rp.sender()
        .send(Answer::OnlineCover {
            key,
            gen,
            song_key: song_key_of(&song),
            outcome: radio::OnlineCoverOutcome::Found(radio::OnlineCoverHit {
                path: online_cover.clone(),
                album: "Studio Album".into(),
                year: Some(1975),
            }),
        })
        .unwrap();
    let res2 = rp.collect(|_| LibraryExtras::default());
    assert!(res2.changed);
    let shown = rp.shown();
    assert_eq!(shown.path, online_cover);
    assert_eq!(shown.album, "Studio Album · 1975", "cover and album text must come from the same record");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transient_cover_schedules_15s_and_45s_retries_and_cancels_on_song_change() {
    assert_eq!(COVER_RETRY_DELAYS, [Duration::from_secs(15), Duration::from_secs(45)]);

    let mut rp = RadioPictures::default();
    let url = "https://jazz.example/live";
    let w = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let (key, gen, song) = w.library.unwrap();
    rp.sender()
        .send(Answer::Library {
            key: key.clone(),
            gen,
            song_key: song_key_of(&song),
            found: LibraryMatch::default(),
        })
        .unwrap();
    let res = rp.collect(|_| LibraryExtras::default());
    assert!(res.online_cover.is_some());

    // Initial transient failure schedules 1st retry at +15s and proceeds to portrait.
    rp.sender()
        .send(Answer::OnlineCover {
            key: key.clone(),
            gen,
            song_key: song_key_of(&song),
            outcome: radio::OnlineCoverOutcome::Transient(radio::RadioError::NoNetwork),
        })
        .unwrap();
    let res1 = rp.collect(|_| LibraryExtras::default());
    assert!(res1.portrait.is_some(), "transient failure must proceed to artist portrait");
    let due1 = rp.cover_retry.as_ref().and_then(|r| r.next_at).expect("1st retry scheduled");
    let rem1 = due1.saturating_duration_since(Instant::now());
    assert!(rem1 >= Duration::from_secs(14) && rem1 <= Duration::from_secs(15));
    assert!(rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true).online_cover.is_none());

    // Simulate 1st retry due -> returns online_cover, then fails transiently again -> schedules +45s.
    rp.cover_retry.as_mut().unwrap().next_at = Some(Instant::now() - Duration::from_millis(10));
    let w_retry1 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    assert!(w_retry1.online_cover.is_some(), "1st retry should fire once due");
    rp.sender()
        .send(Answer::OnlineCover {
            key: key.clone(),
            gen,
            song_key: song_key_of(&song),
            outcome: radio::OnlineCoverOutcome::Transient(radio::RadioError::NoNetwork),
        })
        .unwrap();
    let _ = rp.collect(|_| LibraryExtras::default());
    let due2 = rp.cover_retry.as_ref().and_then(|r| r.next_at).expect("2nd retry scheduled");
    let rem2 = due2.saturating_duration_since(Instant::now());
    assert!(rem2 >= Duration::from_secs(44) && rem2 <= Duration::from_secs(45));

    // Simulate 2nd retry due -> fails transiently again -> no 3rd retry for this song.
    rp.cover_retry.as_mut().unwrap().next_at = Some(Instant::now() - Duration::from_millis(10));
    let w_retry2 = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    assert!(w_retry2.online_cover.is_some(), "2nd retry should fire once due");
    rp.sender()
        .send(Answer::OnlineCover {
            key: key.clone(),
            gen,
            song_key: song_key_of(&song),
            outcome: radio::OnlineCoverOutcome::Transient(radio::RadioError::NoNetwork),
        })
        .unwrap();
    let _ = rp.collect(|_| LibraryExtras::default());
    assert!(rp.cover_retry.as_ref().and_then(|r| r.next_at).is_none(), "no more than 2 retries per song");

    // Song change clears any pending retry for the old song.
    let _ = rp.observe(url, "Jazz FM", "", "John Coltrane - Blue Train", false, true);
    assert!(rp.cover_retry.is_none());
}

#[test]
fn online_cover_for_same_album_preserves_known_library_year() {
    let dir = std::env::temp_dir().join(format!("chiltuipa-rcover-same-alb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let online_cover = temp_png(&dir, "kob.png");
    let url = "https://jazz.example/live";

    let mut rp = RadioPictures::default();
    let w = rp.observe(url, "Jazz FM", "", "Miles Davis - So What", false, true);
    let (key, gen, song) = w.library.unwrap();
    rp.sender()
        .send(Answer::Library {
            key: key.clone(),
            gen,
            song_key: song_key_of(&song),
            found: LibraryMatch {
                cover: None,
                album_id: 1,
                album: "Kind of Blue".into(),
                album_certain: true,
                ..Default::default()
            },
        })
        .unwrap();
    let _ = rp.collect(|_| LibraryExtras {
        standin_cover: None,
        album_certain: true,
        year: Some(1959),
        artist_photo: None,
    });
    rp.sender()
        .send(Answer::OnlineCover {
            key,
            gen,
            song_key: song_key_of(&song),
            outcome: radio::OnlineCoverOutcome::Found(radio::OnlineCoverHit {
                path: online_cover.clone(),
                album: "Kind of Blue".into(),
                year: None,
            }),
        })
        .unwrap();
    let _ = rp.collect(|_| LibraryExtras::default());
    let shown = rp.shown();
    assert_eq!(shown.path, online_cover);
    assert_eq!(shown.album, "Kind of Blue · 1959");

    let _ = std::fs::remove_dir_all(&dir);
}
