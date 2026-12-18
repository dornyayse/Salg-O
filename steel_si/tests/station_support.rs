//! Whether this build can drive a station, held to the platform it was built for.
//!
//! The value is a `cfg`, so the only way it is wrong is if somebody changes the predicate
//! without meaning to — which is exactly the change that would silently give an Android
//! build a station screen that can never find anything, or take one away from Windows.

// The reader and its transports, which a build for the browser leaves out.
#![cfg(feature = "station")]

/// Every desktop platform drives a station; that is what the app is for.
#[cfg(not(target_os = "android"))]
#[test]
fn a_desktop_build_can_host_a_station() {
    assert!(
        steel_si::can_host_station(),
        "the machine at the finish is the one with the cable in it",
    );
    assert_eq!(steel_si::why_no_station(), None);
}

/// Android cannot, and says why rather than reporting an empty list of devices.
#[cfg(target_os = "android")]
#[test]
fn android_cannot_and_explains_itself() {
    assert!(!steel_si::can_host_station());
    let reason = steel_si::why_no_station().expect("a refusal has to come with a reason");
    assert!(reason.contains("Android"), "the reason names the platform: {reason}");
}

/// A station is only offered where there is a transport to reach one with.
#[test]
fn the_answer_agrees_with_the_transports_that_were_built() {
    let any_transport = cfg!(feature = "serial") || cfg!(feature = "hid");
    if !any_transport {
        assert!(!steel_si::can_host_station());
    }
    // And the two halves never disagree: a reason exists exactly when it cannot host one.
    assert_eq!(steel_si::can_host_station(), steel_si::why_no_station().is_none());
}
