// Only the interface calls it, and that is not compiled for the host.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod app_core;
mod backup;
mod history;
mod media;
mod mobile;
mod socket;
mod store;
mod times;

#[cfg(target_os = "android")]
mod slint_ui;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    slint_ui::run(app);
}
