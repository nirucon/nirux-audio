fn main() {
    // audiogate replaces malloc, syscall and pthread_mutex_lock for the
    // plugin libraries it loads (the real-time checks): export them.
    println!("cargo:rustc-link-arg-bin=audiogate=-rdynamic");
}
