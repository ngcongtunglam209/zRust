// Only the interface calls it, and that is not compiled for the host.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod app_core;
mod backup;
#[cfg(feature = "kotlin-ui")]
mod bridge;
#[cfg(any(test, feature = "kotlin-ui"))]
mod events;
mod history;
mod media;
mod mobile;
mod socket;
mod store;
mod times;

#[cfg(all(target_os = "android", feature = "slint-ui"))]
mod slint_ui;

#[cfg(all(target_os = "android", feature = "slint-ui"))]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint_ui::run(app);
}
