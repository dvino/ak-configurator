//! Offline transaction checks; scripted saved bytes do not prove physical durability.
use super::*;

fn install_bootstrap_reader(recorder: &crate::hid::TestHidRecorder, rom: Vec<u8>) {
    recorder.respond_by(move |p| {
        let mut reply = [0u8; 32];
        match (p[0], p[1]) {
            (0xfd, 0) => {
                let address = usize::from(u16::from_be_bytes([p[2], p[3]]));
                let count = usize::from(p[4]);
                reply[..5].copy_from_slice(&p[..5]);
                reply[5..5 + count].copy_from_slice(&rom[address..address + count]);
            }
            (0xfd, 1) => reply[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
            (1, 0) => {
                reply[0] = 1;
                reply[2] = 9;
            }
            (0xfe, 0) => {
                reply[..4].copy_from_slice(&6u32.to_le_bytes());
                reply[4..12].copy_from_slice(&crate::ak820::VIAL_UID.to_le_bytes());
            }
            _ => panic!("unexpected bootstrap packet"),
        }
        Some(Ok(reply))
    });
}

/// Feed complete programs through both production readers. This is separate
/// from the eligibility and packing tests, which start with an identified CODE.
pub(crate) fn exercise_update_connection(rom: &[u8], expected: &crate::ak820_update::Source) {
    for diagnostic in [false, true] {
        let (hid, recorder) = HidDevice::test_ak820_device(false);
        install_bootstrap_reader(&recorder, rom.to_vec());
        if diagnostic {
            let (source, status) = hid
                .ak820_diagnostic_bootstrap(&AtomicBool::new(false))
                .unwrap();
            assert!(status.ensure_ready().is_ok());
            assert!(source == *expected);
        } else {
            hid.verify_ak820_firmware(|_| Ok(())).unwrap();
        }
        let requests = recorder.requests();
        let at = requests.iter().position(|p| p[..2] == [0xfd, 1]).unwrap();
        assert!(requests[..at].iter().all(|p| p[..2] == [0xfd, 0]));
        let measured: usize = requests[..at].iter().map(|p| usize::from(p[4])).sum();
        let code_end = crate::ak820_storage::nvm_start(expected.schema()).unwrap();
        assert_eq!(measured, 64 + code_end - crate::ak820_image_pack::APP_START);
        assert!(hid.ak820_update_source().as_ref() == Some(expected));
        assert!(hid.ak820_update_control());
        assert_eq!(hid.ak820_image().is_some(), expected.supports_editor());
        assert!(!hid.ak820_editing_ready() && !hid.ak820_saved_writes_allowed());
        if !expected.supports_editor() {
            assert!(hid.ak820_enable_settings().is_err());
            assert!(hid.unlock_start().is_err());
            assert!(!hid.ak820_os_indicator_available());
            assert_eq!(recorder.requests().len(), requests.len());
        }
    }
}

// Explicitly run with AK820_BETA7_PERMANENT_PATH pointing to the privately
// reconstructed 51136-byte beta.7 permanent payload. Never commit it.
#[test]
#[ignore = "requires private beta.7 permanent payload in AK820_BETA7_PERMANENT_PATH"]
fn diagnostic_bootstrap_exact_beta7_private_payload() {
    let path = std::env::var_os("AK820_BETA7_PERMANENT_PATH")
        .expect("AK820_BETA7_PERMANENT_PATH is required for the ignored private-input test");
    let payload = std::fs::read(path).expect("cannot read private permanent payload");
    assert_eq!(payload.len(), 0xc7c0);
    for mutation in ["none", "code", "mode", "schema", "digest"] {
        let mut rom = vec![0u8; 65536];
        rom[0x2800..0xefc0].copy_from_slice(&payload);
        match mutation {
            "code" => rom[0x2800] ^= 1,
            "mode" => rom[0xef89] = 1,
            "schema" => rom[0xef8c..0xef90].copy_from_slice(&0x082002u32.to_le_bytes()),
            "digest" => rom[0xef90] ^= 1,
            _ => {}
        }
        let candidate = crate::ak820_image_pack::identify_catalog_payload(&rom[0x2800..0xefc0]);
        if mutation == "none" {
            assert_eq!(candidate.unwrap(), ImageContract::CurrentMain);
        } else {
            assert!(
                candidate.is_err(),
                "unexpected accepted package for {mutation}"
            );
        }
        let (hid, recorder) = HidDevice::test_ak820_device(false);
        install_bootstrap_reader(&recorder, rom);
        let result = hid.ak820_diagnostic_bootstrap(&AtomicBool::new(false));
        let requests = recorder.requests();
        let first_status = requests.iter().position(|p| p[..2] == [0xfd, 1]);
        if mutation != "none" {
            assert!(result.is_err());
            assert!(first_status.is_none());
            let count = requests.len();
            assert!(hid.ak820_diagnostic_status().is_err());
            assert_eq!(recorder.requests().len(), count);
        } else {
            assert_eq!(result.unwrap().0, crate::ak820_update::Source::current());
            let at = first_status.expect("FD01 after complete CODE");
            assert!(requests[..at].iter().all(|p| p[..2] == [0xfd, 0]));
            assert_eq!(
                requests[at..]
                    .iter()
                    .map(|p| (p[0], p[1]))
                    .collect::<Vec<_>>(),
                vec![(0xfd, 1), (1, 0), (0xfd, 1), (0xfe, 0), (0xfd, 1)]
            );
            let code_bytes: usize = requests[..at]
                .iter()
                .filter(|p| u16::from_be_bytes([p[2], p[3]]) < 0xd700)
                .map(|p| usize::from(p[4]))
                .sum();
            assert_eq!(code_bytes, 0xaf00);
        }
    }
}

#[test]
fn diagnostic_bootstrap_unknown_manifest_stops_without_fd01_or_retry() {
    let (hid, recorder) = HidDevice::test_ak820_device(false);
    recorder.respond_by(|p| {
        let mut reply = [0; 32];
        reply[..5].copy_from_slice(&p[..5]);
        Some(Ok(reply))
    });
    assert!(hid
        .ak820_diagnostic_bootstrap(&AtomicBool::new(false))
        .is_err());
    assert!(recorder.requests().iter().all(|p| p[..2] == [0xfd, 0]));
    let count = recorder.requests().len();
    assert!(hid
        .ak820_diagnostic_bootstrap(&AtomicBool::new(false))
        .is_err());
    assert_eq!(recorder.requests().len(), count);
}

#[test]
fn diagnostic_bootstrap_cancelled_before_open_sends_no_packets() {
    let (hid, recorder) = HidDevice::test_ak820_device(false);
    assert!(hid
        .ak820_diagnostic_bootstrap(&AtomicBool::new(true))
        .is_err());
    assert!(recorder.requests().is_empty());
    assert!(hid.ak820_failure().is_some());
    assert!(!hid.ak820_editing_ready());
}

#[test]
fn diagnostic_bootstrap_cancels_at_the_next_packet_boundary() {
    let (hid, recorder) = HidDevice::test_ak820_device(false);
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    recorder.respond_by(move |request| {
        let mut reply = [0; 32];
        reply[..5].copy_from_slice(&request[..5]);
        flag.store(true, Ordering::Release);
        Some(Ok(reply))
    });
    assert!(hid.ak820_diagnostic_bootstrap(&cancel).is_err());
    let sent = recorder.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(&sent[0][..2], &[0xfd, 0]);
}

#[test]
fn diagnostic_status_requires_reviewed_image_and_latches_transport_failure() {
    let (unknown, record) = HidDevice::test_ak820_device(false);
    assert!(unknown.ak820_diagnostic_status().is_err());
    assert!(record.requests().is_empty());
    let (hid, recorder) = HidDevice::test_preverified_ak820_image(ImageContract::CurrentMain);
    recorder.respond_by(|_| Some(Err("synthetic timeout".into())));
    assert!(hid.ak820_diagnostic_status().is_err());
    assert_eq!(recorder.requests().len(), 1);
    assert!(hid.ak820_diagnostic_status().is_err());
    assert_eq!(recorder.requests().len(), 1);
}

#[test]
fn diagnostic_status_refuses_preidentified_beta4_without_io() {
    let (hid, recorder) = HidDevice::test_ak820_device(false);
    hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(ImageContract::Beta4(
        crate::app::ak820_profile::ProfileId::Main,
    ));
    assert!(hid.ak820_diagnostic_status().is_err());
    assert!(recorder.requests().is_empty());
}

#[test]
fn diagnostic_status_reports_faults_without_getters_or_retry() {
    for offset in [4, 6, 7, 10, 18] {
        let (hid, recorder) = HidDevice::test_preverified_ak820_image(ImageContract::CurrentMain);
        recorder.respond_by(move |_| {
            let mut reply = [0; 32];
            reply[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
            reply[offset] = 1;
            Some(Ok(reply))
        });
        let status = hid.ak820_diagnostic_status().unwrap();
        assert!(status.ensure_ready().is_err());
        assert_eq!(recorder.requests().len(), 1);
        assert_eq!(&recorder.requests()[0][..2], &[0xfd, 1]);
        assert!(!hid.ak820_editing_ready());
    }
}

fn atomic_palette_device(
    initial_mode: u8,
    fail_chunk: Option<u8>,
) -> (HidDevice, super::super::TestHidRecorder) {
    atomic_palette_device_cancellable(initial_mode, fail_chunk, None)
}

fn atomic_palette_device_cancellable(
    initial_mode: u8,
    fail_chunk: Option<u8>,
    cancel_on_read: Option<(std::sync::Arc<AtomicBool>, usize)>,
) -> (HidDevice, super::super::TestHidRecorder) {
    atomic_palette_device_with_layers(initial_mode, fail_chunk, cancel_on_read, None)
}

// A status adapter around the existing Direct fake; it does not identify an image.
fn atomic_palette_device_with_layers(
    initial_mode: u8,
    fail_chunk: Option<u8>,
    cancel_on_read: Option<(std::sync::Arc<AtomicBool>, usize)>,
    layer_response: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
) -> (HidDevice, super::super::TestHidRecorder) {
    let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
    let mut fake = crate::ak820_rgb::direct::tests::Fake::default();
    fake.fail_chunk = fail_chunk;
    let mut mode = [initial_mode, 0, 42, 80, 200, 100];
    let mut palette_reads = 0;
    log.respond_by(move |p| {
        if p[..2] == [8, 0x46] {
            palette_reads += 1;
            if let Some((cancel, at)) = &cancel_on_read {
                if palette_reads == *at {
                    cancel.store(true, Ordering::Release);
                }
            }
        }
        let mut r = *p;
        match (p[0], p[1]) {
            (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
            (8, 0x41) => r[2..8].copy_from_slice(&mode),
            (7, 0x41) => mode.copy_from_slice(&p[2..8]),
            _ => {
                let mut reply = match fake.send(p) {
                    Ok(reply) => reply,
                    Err(error) => return Some(Err(error.to_string())),
                };
                if p[..2] == [8, 0x47] && p[11] == 1 {
                    if let Some(response) = &layer_response {
                        match response.load(Ordering::Acquire) {
                            mask @ 0..=0x3f => reply[11] = 0x80 | mask,
                            0x40 => reply[11] = 1, // legacy echo / unlock rejection
                            0x41 => reply[11] = 0x40, // invalid tag
                            0x42 => {
                                reply[11] = 0x80;
                                reply[12] = 1;
                            }
                            0x43 => {
                                reply[11] = 0x80;
                                reply[10] |= 4;
                            }
                            _ => {
                                reply[11] = 0x80;
                                reply[2] = 7;
                            }
                        }
                    }
                }
                return Some(Ok(reply));
            }
        }
        Some(Ok(r))
    });
    (hid, log)
}

#[test]
fn direct_reference_import_uses_fresh_generation_without_mode_or_persistence_writes() {
    let imported = crate::ak820_rgb::direct::Snapshot {
        generation: 42,
        flags: 0,
        hsv: [[5, 70, 100]; 82],
    };
    for initial_mode in [0, 1, 2] {
        let (hid, log) = atomic_palette_device(initial_mode, None);
        hid.ak820_restore_direct_palette(&imported).unwrap();
        let actual = hid.ak820_direct_snapshot().unwrap();
        assert_eq!(actual.hsv, [[5, 70, 100]; 82]);
        assert_eq!(actual.generation, 0); // Scripted fresh u32::MAX wraps; imported 42 is not used.
        let sent = log.requests();
        let mut begin = [0; 32];
        begin[..10].copy_from_slice(&[7, 0x43, 1, 82, 1, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        let begins: Vec<_> = sent.iter().filter(|p| p[..2] == [7, 0x43]).collect();
        assert_eq!(begins, vec![&begin]);
        let chunks: Vec<_> = sent.iter().filter(|p| p[..2] == [7, 0x44]).collect();
        assert_eq!(chunks.len(), 11);
        let mut first = [0; 32];
        first[..6].copy_from_slice(&[7, 0x44, 1, 0, 0, 8]);
        first[6..30].copy_from_slice(&[5, 70, 100].repeat(8));
        assert_eq!(*chunks[0], first);
        let mut last = [0; 32];
        last[..12].copy_from_slice(&[7, 0x44, 1, 0, 80, 2, 5, 70, 100, 5, 70, 100]);
        assert_eq!(*chunks[10], last);
        let mut commit = [0; 32];
        commit[..4].copy_from_slice(&[7, 0x45, 1, 0]);
        let commits: Vec<_> = sent.iter().filter(|p| p[..2] == [7, 0x45]).collect();
        assert_eq!(commits, vec![&commit]);
        assert!(!sent.iter().any(|p| {
            p[..2] == [7, 0x41] || p[..2] == [7, 0x42] || p[..2] == [7, 0x46] || p[0] == 9
        }));
        assert!(hid.ak820_failure().is_none());
    }
}

#[test]
fn direct_reference_import_refuses_invalid_read_only_and_unknown_sessions_before_io() {
    let mut imported = crate::ak820_rgb::direct::Snapshot {
        generation: 42,
        flags: 0,
        hsv: [[5, 70, 100]; 82],
    };
    let (hid, log) = atomic_palette_device(1, None);
    imported.hsv[81][2] = 161;
    assert_eq!(
        hid.ak820_restore_direct_palette(&imported)
            .unwrap_err()
            .to_string(),
        "Direct RAM brightness exceeds contract"
    );
    assert!(log.requests().is_empty());
    assert!(hid.ak820_failure().is_none());
    imported.hsv[81][2] = 100;
    let session = super::super::ReadOnlyHidSession::default();
    let (hid, log) = HidDevice::test_read_only_device(session.clone());
    assert!(hid.ak820_restore_direct_palette(&imported).is_err());
    assert!(log.requests().is_empty());
    assert_eq!(session.refused_requests().len(), 1);
    let (hid, log) = HidDevice::test_device();
    assert_eq!(
        hid.ak820_restore_direct_palette(&imported)
            .unwrap_err()
            .to_string(),
        "Not an AK820 session"
    );
    assert!(log.requests().is_empty());
}

#[test]
fn direct_reference_import_latches_chunk_failure_without_retry_commit_or_restore() {
    let imported = crate::ak820_rgb::direct::Snapshot {
        generation: 42,
        flags: 0,
        hsv: [[5, 70, 100]; 82],
    };
    let (hid, log) = atomic_palette_device(1, Some(24));
    assert!(hid.ak820_restore_direct_palette(&imported).is_err());
    let sent = log.requests();
    assert_eq!(&sent.last().unwrap()[..6], &[7, 0x44, 1, 0, 24, 8]);
    assert_eq!(sent.iter().filter(|p| p[..2] == [7, 0x43]).count(), 1);
    assert_eq!(sent.iter().filter(|p| p[..2] == [7, 0x44]).count(), 4);
    assert!(!sent.iter().any(|p| {
        p[..2] == [7, 0x41]
            || p[..2] == [7, 0x42]
            || p[..2] == [7, 0x45]
            || p[..2] == [7, 0x46]
            || p[0] == 9
    }));
    assert!(hid.ak820_failure().is_some());
    assert!(!hid.ak820_editing_ready());
    assert!(hid.ak820_restore_direct_palette(&imported).is_err());
    assert_eq!(log.requests(), sent);
}

#[test]
fn direct_v1_cancellation_during_snapshot_or_commit_readback_stops_at_that_packet() {
    for read in [1, 13] {
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let (hid, log) = atomic_palette_device_cancellable(1, None, Some((cancel.clone(), read)));
        assert!(matches!(
            hid.ak820_stream_rgb_frame(&[[30; 3]; 82], None, &cancel)
                .unwrap(),
            Ak820RgbStreamResult::Cancelled
        ));
        let sent = log.requests();
        assert_eq!(&sent.last().unwrap()[..2], &[8, 0x46]);
        assert_eq!(sent.iter().filter(|p| p[..2] == [8, 0x46]).count(), read);
        assert_eq!(
            sent.iter().filter(|p| p[..2] == [7, 0x45]).count(),
            usize::from(read == 13)
        );
        assert!(!sent.iter().any(|p| p[..2] == [7, 0x46] || p[0] == 9));
        let state = hid.ak820.as_ref().unwrap().lock().unwrap();
        assert!(state.rgb_owner.is_none());
        assert!(state.failure.is_none());
    }
}

#[test]
fn direct_v1_restore_cancellation_during_readback_retires_owner_without_more_packets() {
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let (hid, log) = atomic_palette_device_cancellable(2, None, Some((cancel.clone(), 25)));
    let owned = start_rgb(&hid);
    assert_eq!(
        hid.ak820_restore_rgb_stream(&owned, &cancel).unwrap(),
        Ak820RgbRestoreResult::Cancelled
    );
    let sent = log.requests();
    assert_eq!(&sent.last().unwrap()[..2], &[8, 0x46]);
    assert_eq!(sent.iter().filter(|p| p[..2] == [7, 0x45]).count(), 2);
    assert_eq!(sent.iter().filter(|p| p[..2] == [7, 0x41]).count(), 1);
    assert!(!sent.iter().any(|p| p[..2] == [7, 0x46] || p[0] == 9));
    assert_eq!(
        hid.ak820_restore_rgb_stream(&owned, &AtomicBool::new(false))
            .unwrap(),
        Ak820RgbRestoreResult::OwnershipLost
    );
    assert_eq!(log.requests().len(), sent.len());
}

#[test]
fn direct_v1_restores_original_palette_including_when_started_in_direct() {
    for initial_mode in [0, 1, 2] {
        let (hid, log) = atomic_palette_device(initial_mode, None);
        let original = hid.ak820_direct_snapshot().unwrap();
        let first = start_rgb(&hid);
        let Ak820RgbStreamResult::Applied(next) = hid
            .ak820_stream_rgb_frame(&[[0; 3]; 82], Some(&first), &AtomicBool::new(false))
            .unwrap()
        else {
            panic!("next frame");
        };
        assert!(next.can_restore_builtin());
        assert_eq!(
            hid.ak820_restore_rgb_stream(&next, &AtomicBool::new(false))
                .unwrap(),
            Ak820RgbRestoreResult::Restored([initial_mode, 0, 42, 80, 200, 100])
        );
        assert_eq!(hid.ak820_direct_snapshot().unwrap().hsv, original.hsv);
        let requests = log.requests();
        assert_eq!(requests.iter().filter(|p| p[..2] == [7, 0x45]).count(), 3);
        assert!(!requests.iter().any(|p| p[..2] == [7, 0x42] || p[0] == 9));
    }
}

#[test]
fn direct_v1_restore_keeps_original_palette_after_older_streams_are_dropped() {
    for initial_mode in [0, 1, 2] {
        let (hid, log) = atomic_palette_device(initial_mode, None);
        let original = hid.ak820_direct_snapshot().unwrap();
        let first = start_rgb(&hid);
        let Ak820RgbStreamResult::Applied(next) = hid
            .ak820_stream_rgb_frame(&[[20, 40, 80]; 82], Some(&first), &AtomicBool::new(false))
            .unwrap()
        else {
            panic!("next frame");
        };
        let survivor = next.clone();
        let before_drop = log.requests().len();
        drop(first);
        drop(next);
        assert_eq!(log.requests().len(), before_drop);
        assert!(survivor.can_restore_builtin());
        assert_eq!(
            hid.ak820_restore_rgb_stream(&survivor, &AtomicBool::new(false))
                .unwrap(),
            Ak820RgbRestoreResult::Restored([initial_mode, 0, 42, 80, 200, 100])
        );
        assert_eq!(hid.ak820_direct_snapshot().unwrap().hsv, original.hsv);
        let requests = log.requests();
        assert_eq!(requests.iter().filter(|p| p[..2] == [7, 0x45]).count(), 3);
        assert!(!requests.iter().any(|p| p[..2] == [7, 0x42] || p[0] == 9));
    }
}

#[test]
fn direct_v1_frame_failure_latches_without_restore_or_fallback() {
    let (hid, log) = atomic_palette_device(1, Some(24));
    assert!(hid.ak820_apply_palette(&[[80; 3]; 82]).is_err());
    let sent = log.requests();
    assert_eq!(sent.iter().filter(|p| p[..2] == [7, 0x44]).count(), 4);
    assert!(!sent
        .iter()
        .any(|p| p[..2] == [7, 0x42] || p[..2] == [7, 0x45] || p[..2] == [7, 0x46]));
    assert!(hid.ak820_apply_palette(&[[0; 3]; 82]).is_err());
    assert_eq!(log.requests().len(), sent.len());
    assert!(!hid.ak820_editing_ready());
}

#[test]
fn direct_getter_requires_exact_contract_before_any_transport() {
    let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::Beta5(
        crate::app::ak820_profile::ProfileId::Main,
    ));
    assert!(hid.ak820_direct_snapshot().is_err());
    assert!(log.requests().is_empty());
    let (hid, log) = atomic_palette_device(0, None);
    let captured = hid.ak820_direct_snapshot().unwrap();
    assert_eq!(captured.hsv, [[17, 99, 73]; 82]);
    assert!(log.requests().iter().all(|p| p[0] == 8));
}

fn palette_device(fail_at: Option<u8>) -> (HidDevice, super::super::TestHidRecorder) {
    atomic_palette_device(2, fail_at)
}

#[test]
fn static_palette_is_bounded_and_never_saves_nvm() {
    let (hid, log) = palette_device(None);
    hid.ak820_apply_palette(&[[160, 0, 0]; 82]).unwrap();
    let requests = log.requests();
    let packets: Vec<_> = requests.iter().filter(|p| p[..2] == [7, 0x44]).collect();
    assert_eq!(packets.len(), 11);
    assert_eq!(packets.iter().map(|p| p[5] as usize).sum::<usize>(), 82);
    for (index, p) in packets.iter().enumerate() {
        assert_eq!(p[4] as usize, index * 8);
        for hsv in p[6..6 + p[5] as usize * 3].as_chunks::<3>().0 {
            assert_eq!(*hsv, [0, 255, 160]);
        }
    }
    assert_eq!(requests.iter().filter(|p| p[..2] == [7, 0x41]).count(), 1);
    assert!(!requests
        .iter()
        .any(|p| p[0] == 9 || p[0] == 0xFE || p[0] == 0x0F));
    assert!(hid.ak820_editing_ready());
}

#[test]
fn palette_timeout_stops_frame_once_and_latches_without_restore() {
    let (hid, log) = palette_device(Some(24));
    assert!(hid.ak820_apply_palette(&[[0, 160, 0]; 82]).is_err());
    let requests = log.requests();
    assert_eq!(requests.iter().filter(|p| p[..2] == [7, 0x44]).count(), 4);
    assert!(!requests.iter().any(|p| p[..2] == [7, 0x41] || p[0] == 9));
    assert!(hid.ak820_apply_palette(&[[0, 0, 160]; 82]).is_err());
    assert_eq!(log.requests().len(), requests.len());
    assert!(!hid.ak820_editing_ready());
}

#[test]
fn palette_rejects_unavailable_profiles_partial_reads_and_invalid_values_before_transport() {
    use crate::app::ak820_profile::ProfileId;
    for (profile, ready) in [(ProfileId::Code, true), (ProfileId::Main, false)] {
        let (hid, log) = HidDevice::test_beta2_ak820_device(profile, ready);
        assert!(hid.ak820_apply_palette(&[[0, 0, 0]; 82]).is_err());
        assert!(log.requests().is_empty());
    }
    let (hid, log) = palette_device(None);
    assert!(hid.ak820_apply_palette(&[[161, 0, 0]; 82]).is_err());
    assert!(log.requests().is_empty());
    let (hid, log) = HidDevice::test_ak820_device(true);
    assert!(hid.ak820_apply_palette(&[[0, 0, 0]; 82]).is_err());
    assert!(log.requests().is_empty());
}

#[cfg(feature = "mcp")]
#[test]
fn shared_frame_gap_retains_the_original_direct_owner_only_during_revalidation() {
    let (hid, log) = palette_device(None);
    let cancel = AtomicBool::new(false);
    let frame = [[42, 0, 0]; 82];
    let Ak820RgbStreamResult::Applied(owner) =
        hid.ak820_stream_rgb_frame(&frame, None, &cancel).unwrap()
    else {
        panic!("first frame must enter Direct");
    };
    hid.ak820_shared_frame_gap(true);
    hid.ak820_enable_settings().unwrap();
    hid.ak820_shared_frame_gap(false);
    assert!(matches!(
        hid.ak820_stream_rgb_frame(&frame, Some(&owner), &cancel)
            .unwrap(),
        Ak820RgbStreamResult::Applied(_)
    ));
    hid.ak820_enable_settings().unwrap();
    let before = log.requests().len();
    assert!(matches!(
        hid.ak820_stream_rgb_frame(&frame, Some(&owner), &cancel)
            .unwrap(),
        Ak820RgbStreamResult::OwnershipLost
    ));
    assert_eq!(log.requests().len(), before);
}

#[test]
fn rgb_stream_skips_only_a_verified_repeat_and_keeps_polling_the_owner() {
    let (hid, log) = palette_device(None);
    let cancel = AtomicBool::new(false);
    let a = [[75, 120, 0]; 82];
    let Ak820RgbStreamResult::Applied(first) = hid
        .ak820_stream_playback_frame(&a, None, &cancel, None)
        .unwrap()
    else {
        panic!("start");
    };
    assert_eq!(first.displayed(), Some((&a, None)));
    let before = log.requests().len();
    let Ak820RgbStreamResult::Applied(second) = hid
        .ak820_stream_playback_frame(&a, Some(&first), &cancel, None)
        .unwrap()
    else {
        panic!("repeat");
    };
    let sent = log.requests();
    assert_eq!(
        sent[before..]
            .iter()
            .map(|p| [p[0], p[1]])
            .collect::<Vec<_>>(),
        [[0xfd, 1], [8, 0x41], [8, 0x47], [8, 0x41], [0xfd, 1]]
    );
    assert!(sent
        .iter()
        .filter(|p| p[..2] == [8, 0x47])
        .all(|p| p[11] == 0));
    assert_eq!(second.direct_generation, first.direct_generation);
    assert_eq!(second.displayed(), Some((&a, None)));
    let mut b = a;
    b[81][2] = 9;
    let Ak820RgbStreamResult::Applied(third) = hid
        .ak820_stream_playback_frame(&b, Some(&second), &cancel, None)
        .unwrap()
    else {
        panic!("changed");
    };
    let changed = log.requests();
    let sent_change = &changed[sent.len()..];
    assert_eq!(sent_change.len(), 35);
    assert_eq!(
        sent_change.iter().filter(|p| p[..2] == [7, 0x44]).count(),
        11
    );
    assert_eq!(
        sent_change.iter().filter(|p| p[..2] == [8, 0x46]).count(),
        12
    );
    assert_ne!(third.direct_generation, second.direct_generation);
    // One-shot callers always demand a fresh logical commit and readback.
    let Ak820RgbStreamResult::Applied(explicit) = hid
        .ak820_stream_rgb_frame(&b, Some(&third), &cancel)
        .unwrap()
    else {
        panic!("explicit");
    };
    assert_eq!(log.requests().len() - changed.len(), 35);
    assert!(explicit.displayed().is_none());
    assert!(!log.requests().iter().any(|p| p[0] == 9));
}

#[test]
fn rgb_stream_same_rgb_yields_to_generation_changes_and_never_retries_on_cancel() {
    for cancel in [false, true] {
        let (hid, log) = palette_device(None);
        let frame = [[21; 3]; 82];
        let Ak820RgbStreamResult::Applied(mut first) = hid
            .ak820_stream_playback_frame(&frame, None, &AtomicBool::new(false), None)
            .unwrap()
        else {
            panic!("start");
        };
        first.direct_generation = Some(first.direct_generation.unwrap().wrapping_sub(1));
        let before = log.requests().len();
        let result = hid
            .ak820_stream_playback_frame(&frame, Some(&first), &AtomicBool::new(cancel), None)
            .unwrap();
        assert!(matches!(
            (cancel, result),
            (true, Ak820RgbStreamResult::Cancelled) | (false, Ak820RgbStreamResult::OwnershipLost)
        ));
        assert_eq!(log.requests().len() - before, if cancel { 0 } else { 3 });
        assert!(log.requests()[before..].iter().all(|p| p[0] != 7));
    }
}

fn test_layer_hints() -> LayerHints {
    let json = serde_json::from_slice(include_bytes!("../assets/ak820/layout.json")).unwrap();
    let mut layout = crate::keyboard::KeyboardLayout::from_vial_json(&json).unwrap();
    layout.layers = vec![vec![crate::keyboard::KeyBinding::Vial(1); layout.keys.len()]; 6];
    layout.layers[5].fill(crate::keyboard::KeyBinding::Vial(0x7820));
    LayerHints::from_layout(&layout, 19).unwrap()
}

#[test]
fn rgb_stream_rejects_unsolicited_and_missing_masks_and_caps_the_sampled_layer() {
    let f = [[30, 70, 50]; 82];
    let hints = test_layer_hints();
    let source = FrameSource::Playback(Some(&hints));
    assert!(FrameSource::Explicit.compose(f, Some(1)).is_err());
    assert!(FrameSource::Playback(None).compose(f, Some(1)).is_err());
    assert!(source.compose(f, None).is_err());
    assert!(source.compose(f, Some(0x80)).is_err());
    assert_eq!(source.compose(f, Some(1)).unwrap(), f);
    assert_eq!(source.compose(f, Some(0x20)).unwrap(), [[19, 0, 19]; 82]);
    let (hid, log) = palette_device(None);
    assert!(hid
        .ak820_stream_playback_frame(&f, None, &AtomicBool::new(false), Some(&hints))
        .is_err());
    if !ImageContract::CurrentMain.layer_status() {
        assert!(
            log.requests().is_empty(),
            "unqualified exact image must not be queried"
        );
    } else {
        // The script models a legacy status echo. Stop before any setter.
        assert_eq!(log.requests().last().unwrap()[11], 1);
        assert!(log.requests().iter().all(|p| p[0] != 7));
    }
}

// Run only in an isolated test-only model where CurrentMain.layer_status() is
// enabled, or after the exact qualified image is pinned. This does not qualify
// the beta.1 image or provide hardware evidence.
#[test]
#[ignore = "requires a qualified layer-status image or isolated test-only capability model"]
fn rgb_stream_layer_status_transport_model() {
    use std::sync::{atomic::AtomicU8, Arc};
    assert!(
        ImageContract::CurrentMain.layer_status(),
        "enable only in an isolated test model or with the qualified pin"
    );
    let mask = Arc::new(AtomicU8::new(0));
    let (hid, log) = atomic_palette_device_with_layers(1, None, None, Some(mask.clone()));
    let (legacy, legacy_log) = atomic_palette_device(1, None);
    let frame = [[30, 70, 50]; 82];
    let cancel = AtomicBool::new(false);
    let hints = test_layer_hints();
    let Ak820RgbStreamResult::Applied(first) = hid
        .ak820_stream_playback_frame(&frame, None, &cancel, Some(&hints))
        .unwrap()
    else {
        panic!("initial frame")
    };
    assert_eq!(first.displayed(), Some((&frame, Some(0)))); // no forced layer zero
    legacy
        .ak820_stream_playback_frame(&frame, None, &cancel, None)
        .unwrap();
    let initial = log.requests();
    let legacy_initial = legacy_log.requests();
    assert_eq!(
        initial.iter().map(|p| &p[..2]).collect::<Vec<_>>(),
        legacy_initial.iter().map(|p| &p[..2]).collect::<Vec<_>>()
    );
    assert_eq!(
        initial
            .iter()
            .filter(|p| p[..2] == [8, 0x47] && p[11] == 1)
            .count(),
        1
    );
    assert!(legacy_initial
        .iter()
        .filter(|p| p[..2] == [8, 0x47])
        .all(|p| p[11] == 0));
    assert_eq!(
        hid.ak820_direct_snapshot().unwrap().hsv,
        frame.map(crate::ak820_rgb::rgb_to_hsv)
    );
    let before = log.requests().len();
    let Ak820RgbStreamResult::Applied(second) = hid
        .ak820_stream_playback_frame(&frame, Some(&first), &cancel, Some(&hints))
        .unwrap()
    else {
        panic!("repeat")
    };
    let repeat = log.requests();
    assert_eq!(
        repeat[before..]
            .iter()
            .map(|p| [p[0], p[1]])
            .collect::<Vec<_>>(),
        [[0xfd, 1], [8, 0x41], [8, 0x47], [8, 0x41], [0xfd, 1]]
    );
    assert_eq!(repeat[before + 2][11], 1);
    mask.store(0x20, Ordering::Release);
    let Ak820RgbStreamResult::Applied(third) = hid
        .ak820_stream_playback_frame(&frame, Some(&second), &cancel, Some(&hints))
        .unwrap()
    else {
        panic!("changed mask")
    };
    let changed = log.requests();
    assert_eq!(changed.len() - repeat.len(), 35);
    let overlay = [[19, 0, 19]; 82];
    assert_eq!(third.displayed(), Some((&overlay, Some(0x20))));
    assert_eq!(
        hid.ak820_direct_snapshot().unwrap().hsv,
        overlay.map(crate::ak820_rgb::rgb_to_hsv)
    );
    let before = log.requests().len();
    assert!(matches!(
        hid.ak820_stream_rgb_frame(&frame, Some(&third), &cancel)
            .unwrap(),
        Ak820RgbStreamResult::Applied(_)
    ));
    assert_eq!(log.requests().len() - before, 35);
    assert!(log.requests()[before..]
        .iter()
        .filter(|p| p[..2] == [8, 0x47])
        .all(|p| p[11] == 0));

    for fault in 0x40..=0x44 {
        for steady in [false, true] {
            let response = Arc::new(AtomicU8::new(0));
            let (hid, log) =
                atomic_palette_device_with_layers(1, None, None, Some(response.clone()));
            let owner = if steady {
                let Ak820RgbStreamResult::Applied(owner) = hid
                    .ak820_stream_playback_frame(&frame, None, &cancel, Some(&hints))
                    .unwrap()
                else {
                    panic!("setup")
                };
                Some(owner)
            } else {
                None
            };
            response.store(fault, Ordering::Release);
            let before = log.requests().len();
            assert!(hid
                .ak820_stream_playback_frame(&frame, owner.as_ref(), &cancel, Some(&hints))
                .is_err());
            let failed = log.requests();
            assert_eq!(failed.last().unwrap()[..2], [8, 0x47]);
            assert_eq!(failed.last().unwrap()[11], 1);
            assert!(failed[before..].iter().all(|p| p[0] != 7));
            assert!(hid
                .ak820_stream_playback_frame(&frame, owner.as_ref(), &cancel, Some(&hints))
                .is_err());
            assert_eq!(log.requests().len(), failed.len());
        }
    }
}

#[test]
fn rgb_stream_enters_direct_once_and_never_saves_frames() {
    let (hid, log) = palette_device(None);
    let cancel = AtomicBool::new(false);
    let Ak820RgbStreamResult::Applied(owned) = hid
        .ak820_stream_rgb_frame(&[[160, 0, 0]; 82], None, &cancel)
        .unwrap()
    else {
        panic!("first frame must enter Direct");
    };
    let before = log.requests().len();
    assert!(matches!(
        hid.ak820_stream_rgb_frame(&[[0, 160, 0]; 82], Some(&owned), &cancel)
            .unwrap(),
        Ak820RgbStreamResult::Applied(_)
    ));
    let sent = log.requests();
    let next = &sent[before..];
    assert_eq!(next.iter().filter(|p| p[..2] == [7, 0x44]).count(), 11);
    assert_eq!(next.iter().filter(|p| p[..2] == [8, 0x41]).count(), 2);
    assert!(!next.iter().any(|p| p[..2] == [7, 0x41] || p[0] == 9));
}

#[test]
fn rgb_stream_failure_at_each_packet_boundary_stops_without_retry_or_restore() {
    for packet in 0..11 {
        let (hid, log) = palette_device(Some(packet * 8));
        let cancel = AtomicBool::new(false);
        assert!(hid
            .ak820_stream_rgb_frame(&[[80; 3]; 82], None, &cancel)
            .is_err());
        let sent = log.requests();
        assert_eq!(
            sent.iter().filter(|p| p[..2] == [7, 0x44]).count(),
            packet as usize + 1
        );
        assert!(!sent.iter().any(|p| p[..2] == [7, 0x41] || p[0] == 9));
        assert!(!hid.ak820_editing_ready());
        assert!(hid
            .ak820_stream_rgb_frame(&[[0; 3]; 82], None, &cancel)
            .is_err());
        assert_eq!(sent.len(), log.requests().len());
    }
}

#[test]
fn rgb_stream_cancellation_is_checked_before_io_and_between_packets() {
    let (hid, log) = palette_device(None);
    assert!(matches!(
        hid.ak820_stream_rgb_frame(&[[0; 3]; 82], None, &AtomicBool::new(true))
            .unwrap(),
        Ak820RgbStreamResult::Cancelled
    ));
    assert!(log.requests().is_empty());
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let mut fake = crate::ak820_rgb::direct::tests::Fake::default();
    log.respond_by(move |p| {
        let mut reply = *p;
        match (p[0], p[1]) {
            (0xFD, 1) => reply[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]),
            (8, 0x41) => reply[2..8].copy_from_slice(&[2, 0, 0, 0, 0, 100]),
            (7, 0x44) => {
                worker_cancel.store(true, Ordering::Release);
                return Some(fake.send(p).map_err(|e| e.to_string()));
            }
            _ => return Some(fake.send(p).map_err(|e| e.to_string())),
        }
        Some(Ok(reply))
    });
    assert!(matches!(
        hid.ak820_stream_rgb_frame(&[[80; 3]; 82], None, &cancel)
            .unwrap(),
        Ak820RgbStreamResult::Cancelled
    ));
    assert_eq!(
        log.requests()
            .iter()
            .filter(|p| p[..2] == [7, 0x44])
            .count(),
        1
    );
    assert!(hid.ak820_editing_ready());
}

#[test]
fn rgb_stream_yields_to_physical_mode_and_color_controls_without_poisoning_settings() {
    for changed_field in [2, 4, 5, 6, 7] {
        let (hid, log) = palette_device(None);
        let cancel = AtomicBool::new(false);
        let Ak820RgbStreamResult::Applied(owned) = hid
            .ak820_stream_rgb_frame(&[[100; 3]; 82], None, &cancel)
            .unwrap()
        else {
            panic!("first frame");
        };
        let mut changed = owned.mode;
        changed[changed_field] = if changed_field == 2 {
            2
        } else {
            changed[changed_field].saturating_sub(1)
        };
        log.respond_by(move |p| {
            let mut r = [0; 32];
            match (p[0], p[1]) {
                (0xFD, 1) => r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]),
                (8, 0x41) => r = changed,
                _ => return Some(Err("stream must not override physical control".into())),
            }
            Some(Ok(r))
        });
        let before = log.requests().len();
        assert!(matches!(
            hid.ak820_stream_rgb_frame(&[[50; 3]; 82], Some(&owned), &cancel)
                .unwrap(),
            Ak820RgbStreamResult::OwnershipLost
        ));
        assert_eq!(log.requests().len() - before, 2);
        assert!(hid.ak820_editing_ready());
    }
}

#[test]
fn rgb_stream_rejects_read_only_sessions_before_transport() {
    let (mut hid, log) = palette_device(None);
    hid.read_only = Some(super::super::ReadOnlyHidSession::default());
    assert!(hid
        .ak820_stream_rgb_frame(&[[0; 3]; 82], None, &AtomicBool::new(false))
        .is_err());
    assert!(log.requests().is_empty());
}

fn start_rgb(hid: &HidDevice) -> Ak820RgbStream {
    let Ak820RgbStreamResult::Applied(token) = hid
        .ak820_stream_rgb_frame(&[[80; 3]; 82], None, &AtomicBool::new(false))
        .unwrap()
    else {
        panic!("start");
    };
    token
}

#[test]
fn rgb_restore_preserves_original_across_frames_and_never_saves() {
    let (hid, log) = palette_device(None);
    let first = start_rgb(&hid);
    assert!(first.can_restore_builtin());
    let Ak820RgbStreamResult::Applied(next) = hid
        .ak820_stream_rgb_frame(&[[0; 3]; 82], Some(&first), &AtomicBool::new(false))
        .unwrap()
    else {
        panic!("frame");
    };
    assert_eq!(
        hid.ak820_restore_rgb_stream(&next, &AtomicBool::new(false))
            .unwrap(),
        Ak820RgbRestoreResult::Restored([2, 0, 42, 80, 200, 100])
    );
    let before = log.requests().len();
    assert_eq!(
        hid.ak820_restore_rgb_stream(&first, &AtomicBool::new(false))
            .unwrap(),
        Ak820RgbRestoreResult::OwnershipLost
    );
    assert_eq!(before, log.requests().len());
    assert!(!log.requests().iter().any(|p| p[0] == 9));
}

#[test]
fn rgb_restore_prior_direct_and_off_are_preserved() {
    for mode in [0, 1] {
        let (hid, log) = atomic_palette_device(mode, None);
        let token = start_rgb(&hid);
        assert!(token.can_restore_builtin());
        assert_eq!(
            hid.ak820_restore_rgb_stream(&token, &AtomicBool::new(false))
                .unwrap(),
            Ak820RgbRestoreResult::Restored([mode, 0, 42, 80, 200, 100])
        );
        assert!(!log.requests().iter().any(|p| p[0] == 9));
    }
}

#[test]
fn rgb_restore_rejects_stale_sessions_new_starts_readonly_and_cancel() {
    let (mut hid, log) = palette_device(None);
    let first = start_rgb(&hid);
    let second = start_rgb(&hid);
    let (other, other_log) = palette_device(None);
    assert_eq!(
        other
            .ak820_restore_rgb_stream(&second, &AtomicBool::new(false))
            .unwrap(),
        Ak820RgbRestoreResult::OwnershipLost
    );
    assert!(other_log.requests().is_empty());
    let before = log.requests().len();
    assert_eq!(
        hid.ak820_restore_rgb_stream(&first, &AtomicBool::new(false))
            .unwrap(),
        Ak820RgbRestoreResult::OwnershipLost
    );
    assert_eq!(
        hid.ak820_restore_rgb_stream(&second, &AtomicBool::new(true))
            .unwrap(),
        Ak820RgbRestoreResult::Cancelled
    );
    hid.read_only = Some(super::super::ReadOnlyHidSession::default());
    assert_eq!(
        hid.ak820_restore_rgb_stream(&second, &AtomicBool::new(false))
            .unwrap(),
        Ak820RgbRestoreResult::OwnershipLost
    );
    assert_eq!(before, log.requests().len());
}

#[test]
fn rgb_restore_yields_to_changed_mode_and_latches_bad_readback() {
    for bad_readback in [false, true] {
        let (hid, log) = palette_device(None);
        let token = start_rgb(&hid);
        let owned_mode = token.mode;
        log.respond_by(move |p| {
            let mut r = *p;
            match (p[0], p[1]) {
                (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
                (8, 0x41) => {
                    r = owned_mode;
                    if !bad_readback {
                        r[2] = 2;
                    }
                }
                (7, 0x41) if bad_readback => {}
                _ => return Some(Err("must stop".into())),
            }
            Some(Ok(r))
        });
        let before = log.requests().len();
        let result = hid.ak820_restore_rgb_stream(&token, &AtomicBool::new(false));
        if bad_readback {
            assert!(result.is_err());
            assert!(!hid.ak820_editing_ready());
        } else {
            assert_eq!(result.unwrap(), Ak820RgbRestoreResult::OwnershipLost);
            assert_eq!(log.requests().len() - before, 2);
        }
        let sent = log.requests().len();
        assert_eq!(
            hid.ak820_restore_rgb_stream(&token, &AtomicBool::new(false))
                .unwrap(),
            Ak820RgbRestoreResult::OwnershipLost
        );
        assert_eq!(sent, log.requests().len());
        assert!(!log.requests().iter().any(|p| p[0] == 9));
    }
}

#[test]
fn rgb_restore_cancellation_after_getter_sends_no_setter() {
    let (hid, log) = palette_device(None);
    let token = start_rgb(&hid);
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let mode = token.mode;
    log.respond_by(move |p| {
        let mut r = *p;
        match (p[0], p[1]) {
            (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
            (8, 0x41) => {
                r = mode;
                worker_cancel.store(true, Ordering::Release);
            }
            _ => return Some(Err("cancelled before setter".into())),
        }
        Some(Ok(r))
    });
    let before = log.requests().len();
    assert_eq!(
        hid.ak820_restore_rgb_stream(&token, &cancel).unwrap(),
        Ak820RgbRestoreResult::Cancelled
    );
    assert_eq!(log.requests().len() - before, 2);
    assert!(hid.ak820_editing_ready());
    assert_eq!(
        hid.ak820_restore_rgb_stream(&token, &AtomicBool::new(false))
            .unwrap(),
        Ak820RgbRestoreResult::OwnershipLost
    );
}

#[test]
fn rgb_restore_storage_timeout_or_unknown_mode_stops_and_latches() {
    for unknown_mode in [false, true] {
        let (hid, log) = palette_device(None);
        let token = start_rgb(&hid);
        log.respond_by(move |p| {
            if !unknown_mode {
                return Some(Err("storage timeout".into()));
            }
            let mut r = *p;
            if p[..2] == [0xfd, 1] {
                r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
            } else if p[..2] == [8, 0x41] {
                r[2] = 255;
            } else {
                return Some(Err("must not restore unknown mode".into()));
            }
            Some(Ok(r))
        });
        let before = log.requests().len();
        assert!(hid
            .ak820_restore_rgb_stream(&token, &AtomicBool::new(false))
            .is_err());
        assert!(!hid.ak820_editing_ready());
        let sent = log.requests();
        assert!(!sent[before..].iter().any(|p| p[0] == 7 || p[0] == 9));
        assert_eq!(
            hid.ak820_restore_rgb_stream(&token, &AtomicBool::new(false))
                .unwrap(),
            Ak820RgbRestoreResult::OwnershipLost
        );
        assert_eq!(sent.len(), log.requests().len());
    }
}

fn stream(first: &[u8]) -> Vec<u8> {
    let mut bytes = first.to_vec();
    bytes.extend([0; 16]);
    bytes
}

fn macro_device(
    unlocked: bool,
    timeout_offset: Option<usize>,
    mismatch: bool,
) -> (HidDevice, super::super::TestHidRecorder) {
    let (hid, log) = HidDevice::test_scripted_settings_transport();
    let mut uploaded = Vec::<u8>::new();
    log.respond_by(move |p| {
        let mut r = [0; 32];
        match (p[0], p[1]) {
            (0xFD, 1) => r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]),
            (0xFE, 5) => {
                r.fill(0xFF);
                r[..6].copy_from_slice(&[u8::from(unlocked), 0, 0, 0, 0, 5]);
            }
            (0x0F, _) => {
                let offset = u16::from_be_bytes([p[1], p[2]]) as usize;
                if timeout_offset == Some(offset) {
                    return Some(Err("injected macro chunk timeout".into()));
                }
                if offset != uploaded.len() {
                    return Some(Err("unexpected macro upload offset".into()));
                }
                uploaded.extend_from_slice(&p[4..4 + p[3] as usize]);
                r = *p;
            }
            (0xFD, 0) if p[2..5] == [0xDE, 0xF0, 3] => {
                r[..5].copy_from_slice(&p[..5]);
                r[6..8].copy_from_slice(&(uploaded.len() as u16).to_le_bytes());
            }
            (0x0E, _) => {
                let offset = u16::from_be_bytes([p[1], p[2]]) as usize;
                let n = p[3] as usize;
                r[..4].copy_from_slice(&p[..4]);
                r[4..4 + n].copy_from_slice(&uploaded[offset..offset + n]);
                if mismatch && offset == 0 {
                    r[4] = b'Z';
                }
            }
            _ => return Some(Err(format!("unexpected transaction request {p:02x?}"))),
        }
        Some(Ok(r))
    });
    (hid, log)
}

fn setters(log: &super::super::TestHidRecorder) -> Vec<[u8; 32]> {
    log.requests()
        .into_iter()
        .filter(|p| p[0] == 0x0F)
        .collect()
}

#[test]
fn macro_rejected_actions_never_reach_a_setter() {
    for operand in [
        vec![1, 5, 1, 0x7C],    // reboot
        vec![1, 5, 0x7C, 0xFF], // encoded low-zero boot keycode
        vec![1, 5, 4, 0x7C],    // unsupported extended keycode
        vec![1, 1, 2],
    ] {
        // unsupported primitive keycode
        let (hid, log) = macro_device(true, None, false);
        assert!(
            hid.set_macro_buffer(&stream(&operand)).is_err(),
            "operand {operand:x?}"
        );
        assert!(
            log.requests().is_empty(),
            "reject before unlock check or writes"
        );
    }
}

#[test]
fn primitive_extended_delay_and_encoded_low_zero_macros_upload() {
    for operand in [
        vec![1, 1, 4, 1, 2, 4, 1, 3, 4],
        vec![1, 5, 0x04, 0x01, 1, 6, 0x04, 0x01, 1, 7, 0x04, 0x01],
        vec![1, 4, 1, 2], // nonzero delay operands are not keycodes
        vec![1, 5, 0x52, 0xFF],
    ] {
        // encoded 0x5200, layer zero
        let (hid, log) = macro_device(true, None, false);
        let bytes = stream(&operand);
        hid.set_macro_buffer(&bytes).unwrap();
        assert!(!setters(&log).is_empty());
        assert!(hid.ak820_editing_ready());
    }
}

#[test]
fn locked_macro_upload_sends_no_setters_or_unlock_commands() {
    let (hid, log) = macro_device(false, None, false);
    assert!(hid.set_macro_buffer(&stream(b"hello")).is_err());
    assert!(setters(&log).is_empty());
    assert_eq!(log.requests().len(), 1);
    assert_eq!(log.requests()[0][..2], [0xFE, 5]);
}

#[test]
fn multi_chunk_macro_upload_publishes_only_complete_logical_stream() {
    let (hid, log) = macro_device(true, None, false);
    let logical = stream(&[b'a'; 60]);
    let mut padded = logical.clone();
    padded.resize(4096, 0);
    hid.set_macro_buffer(&padded).unwrap();
    let writes = setters(&log);
    assert_eq!(writes.len(), 3);
    let mut actual = Vec::new();
    for (index, p) in writes.iter().enumerate() {
        assert_eq!(u16::from_be_bytes([p[1], p[2]]) as usize, index * 28);
        actual.extend_from_slice(&p[4..4 + p[3] as usize]);
    }
    assert_eq!(actual, logical);
    assert_eq!(writes.last().unwrap()[3], 20);
}

#[test]
fn chunk_timeout_stops_once_and_latches_session() {
    let (hid, log) = macro_device(true, Some(28), false);
    assert!(hid.set_macro_buffer(&stream(&[b'a'; 90])).is_err());
    assert_eq!(setters(&log).len(), 2);
    assert!(!log.requests().iter().any(|p| p[0] == 0x0E));
    assert!(hid.ak820_failure().is_some());
    let before = log.requests().len();
    assert!(hid.set_macro_buffer(&stream(b"next")).is_err());
    assert_eq!(log.requests().len(), before);
}

#[test]
fn final_macro_readback_mismatch_latches_session() {
    let (hid, log) = macro_device(true, None, true);
    assert!(hid.set_macro_buffer(&stream(b"abc")).is_err());
    assert_eq!(setters(&log).len(), 1);
    assert!(log.requests().iter().any(|p| p[0] == 0x0E));
    assert!(!hid.ak820_editing_ready());
    let before = log.requests().len();
    assert!(hid.usb_send(&[9]).is_err());
    assert_eq!(log.requests().len(), before);
}

#[test]
fn rgb_save_checks_scripted_persistent_bytes_and_latches_mismatch() {
    for bad_saved_value in [false, true] {
        let (hid, log) = HidDevice::test_scripted_settings_transport();
        log.respond_by(move |p| {
            let mut r = [0; 32];
            match (p[0], p[1]) {
                (0xFD, 1) => r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]),
                (9, _) => r = *p,
                (8, 0x41) => r[..8].copy_from_slice(&[8, 0x41, 2, 0, 42, 80, 200, 100]),
                (0xFD, 0) if p[2..5] == [0xD7, 0x18, 8] => {
                    r[..5].copy_from_slice(&p[..5]);
                    r[5..13].copy_from_slice(&[
                        5,
                        80,
                        200,
                        if bad_saved_value { 99 } else { 100 },
                        42,
                        0,
                        0,
                        0,
                    ]);
                }
                _ => return Some(Err(format!("unexpected RGB request {p:02x?}"))),
            }
            Some(Ok(r))
        });
        assert_eq!(hid.usb_send(&[9]).is_err(), bad_saved_value);
        assert!(log
            .requests()
            .iter()
            .any(|p| p[..5] == [0xFD, 0, 0xD7, 0x18, 8]));
        assert_eq!(hid.ak820_failure().is_some(), bad_saved_value);
        if bad_saved_value {
            let before = log.requests().len();
            assert!(hid.usb_send(&[9]).is_err());
            assert_eq!(log.requests().len(), before);
        }
    }
}

#[test]
fn guarded_rgb_cancels_at_each_packet_boundary_and_latches_failure() {
    // The same responder models successful SET, GET and durable SAVE.
    for (save, cancel_after) in (0..=4)
        .map(|n| (false, n))
        .chain((0..=9).map(|n| (true, n)))
        .chain([(false, usize::MAX), (true, usize::MAX)])
    {
        let (hid, log) = HidDevice::test_scripted_settings_transport();
        let cancel = std::sync::Arc::new(AtomicBool::new(cancel_after == 0));
        let flag = cancel.clone();
        let mut count = 0;
        log.respond_by(move |p| {
            count += 1;
            let mut r = *p;
            match (p[0], p[1]) {
                (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
                (7, 0x41) | (9, _) => {}
                (8, 0x41) => r[..8].copy_from_slice(&[8, 0x41, 2, 0, 42, 80, 200, 100]),
                (0xfd, 0) => {
                    r[..5].copy_from_slice(&p[..5]);
                    r[5..13].copy_from_slice(&[5, 80, 200, 100, 42, 0, 0, 0]);
                }
                _ => panic!("unexpected packet"),
            }
            if count == cancel_after {
                flag.store(true, Ordering::Release);
            }
            Some(Ok(r))
        });
        let result = hid.ak820_set_rgb_guarded(2, 42, 80, 200, 100, save, &cancel);
        let requests = log.requests();
        if cancel_after == usize::MAX {
            assert!(result.is_ok());
            let expected = vec![
                (0xfd, 1),
                (7, 0x41),
                (8, 0x41),
                (0xfd, 1),
                (0xfd, 1),
                (9, 0),
                (8, 0x41),
                (0xfd, 0),
                (0xfd, 1),
            ];
            assert_eq!(
                requests.iter().map(|p| (p[0], p[1])).collect::<Vec<_>>(),
                expected[..if save { 9 } else { 4 }]
            );
        } else {
            assert_eq!(requests.len(), cancel_after);
            if cancel_after < if save { 9 } else { 4 } {
                assert!(result.is_err());
            }
            if result.is_err() {
                assert!(hid.ak820_failure().is_some());
                assert!(hid
                    .ak820_set_rgb_guarded(2, 42, 80, 200, 100, save, &AtomicBool::new(false))
                    .is_err());
                assert_eq!(log.requests().len(), requests.len());
            }
        }
    }
}

#[test]
fn guarded_rgb_rejects_read_only_and_unverified_without_packets() {
    let (mut hid, log) = HidDevice::test_ak820_device(true);
    hid.read_only = Some(Default::default());
    for save in [false, true] {
        assert!(hid
            .ak820_prevalidate_rgb(2, 42, 80, 200, 100, save)
            .is_err());
        assert!(hid
            .ak820_set_rgb_guarded(2, 42, 80, 200, 100, save, &AtomicBool::new(false))
            .is_err());
    }
    assert!(log.requests().is_empty());
    let (hid, log) = HidDevice::test_ak820_device(false);
    assert!(hid
        .ak820_prevalidate_rgb(2, 42, 80, 200, 100, false)
        .is_err());
    assert!(log.requests().is_empty());
    let (hid, log) = HidDevice::test_ak820_device(true);
    hid.ak820.as_ref().unwrap().lock().unwrap().image = Some(ImageContract::Beta5(
        crate::app::ak820_profile::ProfileId::Main,
    ));
    for save in [false, true] {
        assert!(hid
            .ak820_prevalidate_rgb(2, 42, 80, 200, 100, save)
            .is_err());
        assert!(hid
            .ak820_set_rgb_guarded(2, 42, 80, 200, 100, save, &AtomicBool::new(false))
            .is_err());
    }
    assert!(allowed_request(&padded_request(&[9]), hid.ak820_image()).is_err());
    assert!(log.requests().is_empty());
}

#[test]
fn guarded_rgb_transport_failures_stop_without_retry() {
    for fail_at in 1..=9 {
        for fault in ["timeout", "disconnect", "mismatch"] {
            let (hid, log) = HidDevice::test_scripted_settings_transport();
            let mut count = 0;
            log.respond_by(move |p| {
                count += 1;
                if count == fail_at && fault != "mismatch" {
                    return Some(Err(fault.into()));
                }
                let mut r = *p;
                match (p[0], p[1]) {
                    (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
                    (7, 0x41) | (9, _) => {}
                    (8, 0x41) => r[..8].copy_from_slice(&[8, 0x41, 2, 0, 42, 80, 200, 100]),
                    (0xfd, 0) => {
                        r[..5].copy_from_slice(&p[..5]);
                        r[5..13].copy_from_slice(&[5, 80, 200, 100, 42, 0, 0, 0]);
                    }
                    _ => panic!("unexpected packet"),
                }
                if count == fail_at {
                    r[0] ^= 0xff;
                }
                Some(Ok(r))
            });
            assert!(hid
                .ak820_set_rgb_guarded(2, 42, 80, 200, 100, true, &AtomicBool::new(false))
                .is_err());
            assert_eq!(
                log.requests().len(),
                fail_at,
                "fault={fault} packet={fail_at}"
            );
            assert!(hid.ak820_failure().is_some());
            assert!(hid
                .ak820_set_rgb_guarded(2, 42, 80, 200, 100, true, &AtomicBool::new(false))
                .is_err());
            assert_eq!(
                log.requests().len(),
                fail_at,
                "retry after fault={fault} packet={fail_at}"
            );
        }
    }
}

#[test]
fn guarded_rgb_save_value_mismatch_requires_saved_read_before_failure() {
    let (hid, log) = HidDevice::test_scripted_settings_transport();
    let mut reads = 0;
    log.respond_by(move |p| {
        let mut r = *p;
        match (p[0], p[1]) {
            (0xfd, 1) => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
            (7, 0x41) | (9, _) => {}
            (8, 0x41) => {
                reads += 1;
                r[..8].copy_from_slice(&[
                    8,
                    0x41,
                    2,
                    0,
                    42,
                    80,
                    200,
                    if reads == 2 { 99 } else { 100 },
                ]);
            }
            (0xfd, 0) => {
                r[..5].copy_from_slice(&p[..5]);
                r[5..13].copy_from_slice(&[5, 80, 200, 100, 42, 0, 0, 0]);
            }
            _ => panic!("unexpected packet"),
        }
        Some(Ok(r))
    });
    assert!(hid
        .ak820_set_rgb_guarded(2, 42, 80, 200, 100, true, &AtomicBool::new(false))
        .is_err());
    assert_eq!(log.requests().len(), 8);
    assert!(hid.ak820_failure().is_some());
    assert!(hid
        .ak820_set_rgb_guarded(2, 42, 80, 200, 100, true, &AtomicBool::new(false))
        .is_err());
    assert_eq!(log.requests().len(), 8);
}

/// Synthetic negative verification fixture: zero CODE cannot match alpha.3.
/// The manifest is constructed from public contract fields, not a ROM capture.
/// These tests establish rejection behavior, with no hardware or image-success claim.
#[test]
fn full_verification_rejects_zero_code_trial_and_unknown_manifest_hash() {
    for case in 0..3 {
        let (hid, log) = HidDevice::test_ak820_device(false);
        let mut manifest = [0u8; 64];
        manifest[..8].copy_from_slice(b"AKV1PKG\0");
        manifest[8] = 1;
        manifest[12..16].copy_from_slice(&0x082004u32.to_le_bytes());
        for (i, pair) in crate::ak820_current::PACKED_CODE_SHA256
            .unwrap()
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
        {
            manifest[16 + i] = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        }
        if case == 1 {
            manifest[9] = 1;
        }
        if case == 2 {
            manifest[16] ^= 1;
        }
        log.respond_by(move |p| {
            let mut r = [0u8; 32];
            match (p[0], p[1]) {
                (1, _) => r[..3].copy_from_slice(&[1, 0, 9]),
                (0xFE, 0) => {
                    r[..4].copy_from_slice(&6u32.to_le_bytes());
                    r[4..12].copy_from_slice(&crate::ak820::VIAL_UID.to_le_bytes());
                }
                (0xFD, 0) => {
                    let address = u16::from_be_bytes([p[2], p[3]]) as usize;
                    let count = p[4] as usize;
                    r[..5].copy_from_slice(&p[..5]);
                    if address >= 0xEF80 && address + count <= 0xEFC0 {
                        r[5..5 + count]
                            .copy_from_slice(&manifest[address - 0xEF80..address - 0xEF80 + count]);
                    } else if !(address >= 0x2800 && address + count <= 0xD700) {
                        return Some(Err("read outside synthetic verification fixture".into()));
                    }
                }
                (0xFD, 1) => r[..4].copy_from_slice(&[0xFD, 1, 1, 0xA8]),
                _ => return Some(Err(format!("unexpected verification request {p:02x?}"))),
            }
            Some(Ok(r))
        });
        let error = hid
            .verify_ak820_firmware(|_| Ok(()))
            .unwrap_err()
            .to_string();
        assert!(!hid.ak820_editing_ready());
        assert!(hid.ak820_enable_settings().is_err());
        let requests = log.requests();
        // Unknown CODE must receive only direct reads: normal VIA/Vial getters
        // could flush dirty firmware NVM, and FD01 is not guessed on old images.
        assert!(requests.iter().all(|p| p[..2] == [0xFD, 0]));
        let code_reads: Vec<_> = requests
            .iter()
            .filter(|p| {
                p[..2] == [0xFD, 0]
                    && (0x2800..0xD700).contains(&(u16::from_be_bytes([p[2], p[3]]) as usize))
            })
            .collect();
        if case == 0 {
            assert!(error.contains("CODE differs"), "{error}");
            assert_eq!(
                code_reads.iter().map(|p| p[4] as usize).sum::<usize>(),
                44800
            );
        } else {
            assert!(
                code_reads.is_empty(),
                "trial and unknown pins must fail before CODE reads"
            );
        }
        let before = log.requests().len();
        assert!(hid.usb_send(&[9]).is_err());
        assert_eq!(
            log.requests().len(),
            before,
            "unverified session must block setters"
        );
    }
}

#[test]
fn ak820_assignment_denies_stale_or_malformed_reads_storage_failure_and_bad_readback() {
    use crate::ak820::AssignmentSlot;
    for slot in [
        AssignmentSlot::Key { row: 0, col: 0 },
        AssignmentSlot::Encoder {
            index: 0,
            direction: 0,
        },
        AssignmentSlot::Encoder {
            index: 0,
            direction: 1,
        },
    ] {
        for failure in [
            "timeout",
            "address",
            "storage",
            "value",
            "set",
            "readback",
            "cancel",
            "source_padding",
            "readback_padding",
        ] {
            let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
            let mut wrote = false;
            let flag = std::sync::Arc::new(AtomicBool::new(false));
            let cancel = flag.clone();
            log.respond_by(move |p| {
                let mut r = *p;
                match (p[0], p[1]) {
                    (0xfd, 1) => {
                        if failure != "storage" {
                            r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]);
                        }
                    }
                    (4, _) | (0xfe, 3) => {
                        if failure == "timeout" {
                            return Some(Err("scripted timeout".into()));
                        }
                        if failure == "cancel" {
                            cancel.store(true, Ordering::Release);
                        }
                        if failure == "address" {
                            if p[0] == 4 {
                                r[1] ^= 1;
                            }
                            return Some(Ok(r));
                        }
                        let value: u16 = if failure == "value" {
                            6
                        } else if wrote && failure != "readback" {
                            5
                        } else {
                            4
                        };
                        if p[0] == 4 {
                            r[4..6].copy_from_slice(&value.to_be_bytes());
                        } else {
                            r[..2].copy_from_slice(&value.to_be_bytes());
                            r[2..4].copy_from_slice(&value.to_be_bytes());
                        }
                        if (!wrote && failure == "source_padding")
                            || (wrote && failure == "readback_padding")
                        {
                            r[31] = 1;
                        }
                    }
                    (5, _) | (0xfe, 4) => {
                        assert!(!wrote, "unexpected retry");
                        wrote = true;
                        if failure == "set" {
                            r[0] ^= 1;
                        }
                    }
                    _ => panic!("unexpected history operation"),
                }
                Some(Ok(r))
            });
            assert!(
                hid.ak820_replace_assignment(0, slot, 4, 5, &flag).is_err(),
                "{failure}"
            );
            let requests = log.requests();
            assert_eq!(
                requests
                    .iter()
                    .filter(|p| p[0] == 5 || p[..2] == [0xfe, 4])
                    .count(),
                usize::from(matches!(failure, "set" | "readback" | "readback_padding")),
                "{failure}"
            );
            assert!(hid
                .ak820_replace_assignment(0, slot, 4, 5, &AtomicBool::new(false))
                .is_err());
            assert_eq!(log.requests().len(), requests.len());
        }
    }
}

#[test]
fn ak820_assignment_zero_requires_a_real_reply_before_and_after_set() {
    use crate::ak820::AssignmentSlot::Key;
    for (from, to) in [(0_u16, 4_u16), (4, 0)] {
        for failure in ["none", "echo", "padding"] {
            let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
            let mut wrote = false;
            log.respond_by(move |p| {
                let mut r = *p;
                match p[0] {
                    0xfd => r[..4].copy_from_slice(&[0xfd, 1, 1, 0xa8]),
                    4 => {
                        let value = if wrote { to } else { from };
                        let seed = if value == 0 { 0xff } else { 0 };
                        assert_eq!(p[..6], [4, 0, 0, 0, seed, seed]);
                        assert!(p[6..].iter().all(|&b| b == 0));
                        if value != 0 || failure != "echo" {
                            r[4..6].copy_from_slice(&value.to_be_bytes());
                        }
                        if value == 0 && failure == "padding" {
                            r[31] = 1;
                        }
                    }
                    5 => {
                        assert!(!wrote);
                        wrote = true;
                    }
                    _ => panic!("unexpected assignment operation"),
                }
                Some(Ok(r))
            });
            let slot = Key { row: 0, col: 0 };
            let cancel = AtomicBool::new(false);
            let result = hid.ak820_replace_assignment(0, slot, from, to, &cancel);
            assert_eq!(
                result.is_ok(),
                failure == "none",
                "{from} -> {to}: {result:?}"
            );
            let requests = log.requests();
            assert_eq!(
                requests.iter().filter(|p| p[0] == 5).count(),
                usize::from(from != 0 || failure == "none")
            );
            if result.is_err() {
                assert!(hid
                    .ak820_replace_assignment(0, slot, from, to, &cancel)
                    .is_err());
                assert_eq!(requests.len(), log.requests().len());
            }
        }
    }
}

#[test]
fn ak820_assignment_invalid_slot_and_unsupported_image_send_nothing() {
    use crate::ak820::AssignmentSlot::{Encoder, Key};
    let (hid, log) = HidDevice::test_loaded_ak820_image(ImageContract::CurrentMain);
    for (layer, slot) in [
        (6, Key { row: 1, col: 0 }),
        (0, Key { row: 16, col: 0 }),
        (
            0,
            Encoder {
                index: 0,
                direction: 2,
            },
        ),
        (
            0,
            Encoder {
                index: 1,
                direction: 0,
            },
        ),
    ] {
        assert!(hid
            .ak820_replace_assignment(layer, slot, 4, 5, &AtomicBool::new(false))
            .is_err());
    }
    assert!(log.requests().is_empty());
    let (hid, log) = HidDevice::test_ak820_device(false);
    assert!(hid
        .ak820_replace_assignment(0, Key { row: 0, col: 0 }, 4, 5, &AtomicBool::new(false))
        .is_err());
    assert!(log.requests().is_empty());
}
