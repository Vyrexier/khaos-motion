//! RAM budget: the app may use `percent` of the machine's RAM, but always leaves `reserve` for other apps.

pub const GB: u64 = 1024 * 1024 * 1024;

pub fn ram_budget(total: u64, percent: u8, reserve_gb: u32) -> u64 {
    let by_percent = total / 100 * percent.clamp(25, 90) as u64;
    let after_reserve = total.saturating_sub(reserve_gb as u64 * GB);
    by_percent.min(after_reserve)
}

/// Bytes of one 8-bit RGBA frame.
pub fn frame_bytes(width: u32, height: u32) -> u64 {
    width as u64 * height as u64 * 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_takes_the_smaller_limit() {
        let total = 16 * GB;
        assert_eq!(ram_budget(total, 60, 4), total / 100 * 60); // 9.6 GB < 12 GB
        assert_eq!(ram_budget(total, 90, 4), 12 * GB); // reserve wins
        assert_eq!(ram_budget(total, 5, 0), total / 100 * 25); // clamped to 25%
        assert_eq!(ram_budget(2 * GB, 60, 4), 0); // tiny machine: nothing left
        assert_eq!(frame_bytes(1080, 1920), 8_294_400);
    }
}
