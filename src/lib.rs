mod backup;
mod history;
mod media;
mod mobile;
mod socket;
mod store;
mod times;

#[cfg(target_os = "android")]
mod app_core;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    app_core::slint_ui::run(app);
}
