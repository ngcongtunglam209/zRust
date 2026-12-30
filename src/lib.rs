mod backup;
mod history;
mod mobile;
mod socket;
mod store;

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    android::run(app);
}
