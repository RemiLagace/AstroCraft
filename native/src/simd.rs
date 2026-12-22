//! Compile la même fonction pour plusieurs processeurs et choisit au lancement.
//!
//! Aucun « multiplier-additionner » fusionné : le résultat est le même sur toutes les machines, et
//! une recette redonne donc exactement la même image ailleurs.

#[macro_export]
macro_rules! dispatch {
    ($vis:vis fn $name:ident($($arg:ident: $ty:ty),* $(,)?) => $body:ident) => {
        #[allow(clippy::too_many_arguments)]
        $vis fn $name($($arg: $ty),*) {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                #[allow(clippy::too_many_arguments)]
                unsafe fn avx2($($arg: $ty),*) {
                    $body($($arg),*)
                }
                if std::arch::is_x86_feature_detected!("avx2") {
                    // SAFETY : le processeur vient de confirmer qu'il connaît AVX2
                    return unsafe { avx2($($arg),*) };
                }
            }
            $body($($arg),*)
        }
    };
}
