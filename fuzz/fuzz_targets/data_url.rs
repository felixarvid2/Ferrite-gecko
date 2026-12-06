#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    lode_fuzz::fuzz_data_url(data);
});
