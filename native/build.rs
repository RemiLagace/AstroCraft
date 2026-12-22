fn main() {
    println!("cargo:rerun-if-changed=sep");
    let mut build = cc::Build::new();
    for name in ["analyse", "convolve", "deblend", "extract", "lutz", "util"] {
        build.file(format!("sep/{name}.c"));
    }
    // SEP se sert de M_PI et de rand_r, que le C strict cache
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|v| v == "msvc");
    build.std(if msvc { "c11" } else { "gnu11" }).define("_USE_MATH_DEFINES", "1");
    build.define("SEP_VERSION_STRING", "\"1.4.1\"").warnings(false).opt_level(3);
    build.flag_if_supported("/experimental:c11atomics").flag_if_supported("-ffp-contract=off");
    build.compile("astrocraft_sep");
}
