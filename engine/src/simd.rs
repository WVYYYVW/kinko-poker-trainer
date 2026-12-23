//! 並列の命令 (SIMD) を使うための道具

/// 立てると、AVX2 があっても使わない (どちらでも結果が同じことを確かめるため)
#[cfg(test)]
pub(crate) static PLAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// この機械で AVX2 が使えるか
#[cfg(target_arch = "x86_64")]
pub(crate) fn wide() -> bool {
    #[cfg(test)]
    if PLAIN.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    std::arch::is_x86_feature_detected!("avx2")
}

/// 中身を AVX2 向けにも作り、使える機械ではそちらを呼ぶ
macro_rules! tuned {
    ($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),* $(,)?) $body:block) => {
        $(#[$m])*
        #[allow(clippy::too_many_arguments)]
        fn $name($($a: $t),*) {
            #[inline(always)]
            #[allow(clippy::too_many_arguments)]
            fn plain($($a: $t),*) $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                #[allow(clippy::too_many_arguments)]
                fn avx2($($a: $t),*) {
                    plain($($a),*)
                }
                if $crate::simd::wide() {
                    // 安全性: AVX2 があることを直前に確かめた。中身は plain と同じ
                    return unsafe { avx2($($a),*) };
                }
            }
            plain($($a),*)
        }
    };
}
pub(crate) use tuned;
