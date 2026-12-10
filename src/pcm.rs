//! Formato de la salida PCM, común a CELT y al decodificador de modos: frecuencias admitidas y
//! conversión de muestras en coma flotante a `i16`.

/// Frecuencias de salida admitidas (RFC 6716 §2).
pub(crate) const SUPPORTED_RATES_HZ: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];
/// Escala de una muestra `i16` en coma flotante: `i16::MIN` pasa a -1,0 (`CELT_SIG_SCALE`).
pub(crate) const I16_FULL_SCALE: f32 = 32_768.0;
/// Factor inverso para normalizar muestras de escala `i16` a `[-1, 1)` (potencia de dos exacta).
pub(crate) const INV_I16_FULL_SCALE: f32 = 1.0 / I16_FULL_SCALE;
/// Dominio de entrada `[-2, +2]` de la no linealidad de recorte suave (`opus_pcm_soft_clip_impl`).
const SOFT_CLIP_DOMAIN: f32 = 2.0;
/// Margen de seguridad relativo (`2,4e-7`, ~`2^-22`) que `opus_pcm_soft_clip_impl` añade al
/// coeficiente cuadrático `a` para evitar que el redondeo supere `±1,0`.
const SOFT_CLIP_MARGIN: f32 = 2.4e-7;
/// Mínima posición de pico para aplicar la rampa lineal inicial en `opus_pcm_soft_clip_impl`.
const SOFT_CLIP_MIN_RAMP_PEAK: usize = 2;

/// Recorte suave de libopus (`opus_pcm_soft_clip_impl`, `src/opus.c`): limita las muestras que
/// superan `[-1, +1]` con una curva cuadrática continua y guarda el estado por canal en
/// `declip_mem` para evitar discontinuidades entre tramas consecutivas.
pub(crate) fn soft_clip(
    pcm: &mut [f32],
    frame_samples: usize,
    channels: usize,
    declip_mem: &mut [f32],
) {
    if channels == 0
        || frame_samples == 0
        || pcm.len() < frame_samples * channels
        || declip_mem.len() < channels
    {
        return;
    }

    // `opus_limit2_checkwithin1`: acota todas las muestras a [-2, +2] e indica si todas estaban
    // ya en [-1, +1] para saltar la búsqueda de picos en el caso normal.
    let mut all_within_1 = true;
    for s in &mut pcm[..frame_samples * channels] {
        let clamped = s.clamp(-SOFT_CLIP_DOMAIN, SOFT_CLIP_DOMAIN);
        *s = clamped;
        if clamped.abs() > 1.0 {
            all_within_1 = false;
        }
    }

    for c in 0..channels {
        let mut a = declip_mem[c];
        // Continúa la no linealidad de la trama anterior hasta el primer cruce por cero.
        for i in 0..frame_samples {
            let idx = i * channels + c;
            if pcm[idx] * a >= 0.0 {
                break;
            }
            let x = pcm[idx];
            pcm[idx] = x + a * x * x;
        }

        let mut curr = 0usize;
        let x0 = pcm[c];
        loop {
            let i = if all_within_1 {
                frame_samples
            } else {
                let mut pos = curr;
                while pos < frame_samples {
                    let v = pcm[pos * channels + c];
                    if v > 1.0 || v < -1.0 {
                        break;
                    }
                    pos += 1;
                }
                pos
            };
            if i == frame_samples {
                a = 0.0;
                break;
            }
            let xi = pcm[i * channels + c];
            let mut peak_pos = i;
            let mut start = i;
            let mut end = i;
            let mut maxval = xi.abs();
            while start > 0 && xi * pcm[(start - 1) * channels + c] >= 0.0 {
                start -= 1;
            }
            while end < frame_samples && xi * pcm[end * channels + c] >= 0.0 {
                let v = pcm[end * channels + c].abs();
                if v > maxval {
                    maxval = v;
                    peak_pos = end;
                }
                end += 1;
            }
            let special = start == 0 && xi * pcm[c] >= 0.0;

            a = (maxval - 1.0) / (maxval * maxval);
            a += a * SOFT_CLIP_MARGIN;
            if xi > 0.0 {
                a = -a;
            }
            for k in start..end {
                let idx = k * channels + c;
                let x = pcm[idx];
                pcm[idx] = x + a * x * x;
            }
            if special && peak_pos >= SOFT_CLIP_MIN_RAMP_PEAK {
                let mut offset = x0 - pcm[c];
                let delta = offset / peak_pos as f32;
                for k in curr..peak_pos {
                    offset -= delta;
                    let idx = k * channels + c;
                    pcm[idx] = (pcm[idx] + offset).clamp(-1.0, 1.0);
                }
            }
            curr = end;
            if curr == frame_samples {
                break;
            }
        }
        declip_mem[c] = a;
    }
}

/// Convierte una muestra `i16` a coma flotante normalizada en `[-1, 1)`.
pub(crate) fn i16_to_float(sample: i16) -> f32 {
    f32::from(sample) * INV_I16_FULL_SCALE
}

/// Convierte una muestra en coma flotante normalizada a `i16`, con empates al par y saturación,
/// como `FLOAT2INT16` de libopus (`celt/float_cast.h`).
pub(crate) fn float_to_i16(sample: f32) -> i16 {
    saturate_to_i16(sample * I16_FULL_SCALE)
}

/// Redondea una muestra a entero, con los empates al par, y la satura al rango de `i16`, como
/// `FLOAT2INT16` de libopus (`celt/float_cast.h`).
pub(crate) fn saturate_to_i16(sample: f32) -> i16 {
    sample
        .round_ties_even()
        .clamp(i16::MIN as f32, i16::MAX as f32) as i16
}

#[cfg(test)]
mod tests {
    use super::{saturate_to_i16, soft_clip};

    /// Como `FLOAT2INT16` de libopus (`celt/float_cast.h`), los empates se redondean al par
    /// (`cvtss2si` o `lrintf` en el modo de redondeo por defecto), no lejos del cero.
    #[test]
    fn los_empates_se_redondean_al_par() {
        let casos = [
            (0.5, 0),
            (1.5, 2),
            (2.5, 2),
            (-0.5, 0),
            (-1.5, -2),
            (-2.5, -2),
            (32_766.5, 32_766),
            (-32_767.5, -32_768),
        ];
        for (muestra, esperado) in casos {
            assert_eq!(saturate_to_i16(muestra), esperado, "muestra {muestra}");
        }
    }

    /// Fuera del rango de `i16` satura igual que `FLOAT2INT16`, que satura antes de redondear.
    #[test]
    fn fuera_de_rango_satura() {
        let casos = [
            (40_000.0, i16::MAX),
            (32_767.5, i16::MAX),
            (-40_000.0, i16::MIN),
            (-32_768.5, i16::MIN),
        ];
        for (muestra, esperado) in casos {
            assert_eq!(saturate_to_i16(muestra), esperado, "muestra {muestra}");
        }
    }

    /// El recorte suave deja intacta cualquier señal en `[-1, 1]`, acota picos a `[-1, 1]` con
    /// curva suave y propaga la memoria `declip_mem` a la trama siguiente.
    #[test]
    fn recorte_suave_acota_picos_y_conserva_memoria_entre_tramas() {
        let mut mem = [0.0f32; 1];
        let mut dentro = [-1.0, -0.5, 0.0, 0.5, 1.0];
        let copia = dentro;
        soft_clip(&mut dentro, 5, 1, &mut mem);
        assert_eq!(dentro, copia);
        assert_eq!(mem[0], 0.0);

        // Pico de 1,5 que llega hasta el final de la trama: deja `mem[0] < 0` para la siguiente.
        let mut trama1 = [0.0, 0.5, 1.5, 1.2];
        soft_clip(&mut trama1, 4, 1, &mut mem);
        assert!(trama1.iter().all(|&x| (-1.0..=1.0).contains(&x)));
        assert!(mem[0] < 0.0);
        // La muestra de 0,5 dentro del mismo lóbulo se atenúa suavemente (distinto de saturar).
        assert!(trama1[1] < 0.5 && trama1[1] > 0.4);

        // La trama siguiente continúa con muestras positivas que usan la memoria `mem[0]`.
        let mut trama2 = [0.8, 0.4, -0.2, -0.4];
        soft_clip(&mut trama2, 4, 1, &mut mem);
        assert!(trama2[0] < 0.8);
        assert!(trama2[1] < 0.4);
        assert_eq!(trama2[2], -0.2);
        assert_eq!(mem[0], 0.0);
    }

    /// Compara `soft_clip` bit a bit con `opus_pcm_soft_clip` de libopus 1.6.1 sobre cuatro tramas
    /// estéreo consecutivas que superan `[-1, +1]` y `[-2, +2]` (`recorte_suave.c`).
    #[test]
    fn recorte_suave_coincide_con_libopus() {
        let datos = include_str!("../tests/datos/recorte_suave.txt");
        let parse_hex =
            |s: &str| f32::from_bits(u32::from_str_radix(s, 16).expect("hexadecimal f32 válido"));
        let mut lineas = datos.lines();
        let mut mem = [0.0f32; 2];
        let mut tramas = 0usize;
        while let Some(cabecera) = lineas.next() {
            let partes: Vec<&str> = cabecera.split_whitespace().collect();
            assert_eq!(partes[0], "trama");
            let muestras: usize = partes[2].parse().unwrap();
            let canales: usize = partes[3].parse().unwrap();
            let mut entrada: Vec<f32> = lineas
                .next()
                .unwrap()
                .split_whitespace()
                .skip(1)
                .map(parse_hex)
                .collect();
            let esperado: Vec<f32> = lineas
                .next()
                .unwrap()
                .split_whitespace()
                .skip(1)
                .map(parse_hex)
                .collect();
            let mem_esperada: Vec<f32> = lineas
                .next()
                .unwrap()
                .split_whitespace()
                .skip(1)
                .map(parse_hex)
                .collect();
            soft_clip(&mut entrada, muestras, canales, &mut mem[..canales]);
            for (i, (&got, &want)) in entrada.iter().zip(&esperado).enumerate() {
                assert_eq!(
                    got.to_bits(),
                    want.to_bits(),
                    "trama {tramas}, muestra {i}: obtenido {got} ({:#010x}) frente a {want} ({:#010x})",
                    got.to_bits(),
                    want.to_bits()
                );
            }
            for c in 0..canales {
                assert_eq!(
                    mem[c].to_bits(),
                    mem_esperada[c].to_bits(),
                    "trama {tramas}, mem[{c}]"
                );
            }
            tramas += 1;
        }
        assert_eq!(tramas, 4);
    }
}
