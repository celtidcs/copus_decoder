//! Barreras de la salida en coma flotante real (`OpusDecoder::decode_float` y
//! `OpusMultistreamDecoder::decode_float`).

use copus_decoder::{OpusDecoder, OpusMultistreamDecoder};

/// Escala de una muestra `i16` en coma flotante.
const ESCALA_I16: f32 = 32_768.0;
/// Umbral para distinguir una muestra con resolución real de coma flotante de un múltiplo exacto
/// de `1 / 32768`.
const UMBRAL_FRACCION: f32 = 1e-4;
/// Paquete CELT de banda completa, 20 ms, estéreo, código 0 (TOC = 0xfc), con carga no nula para
/// excitar energías y coeficientes espectrales.
fn paquete_celt_no_silencioso() -> Vec<u8> {
    let mut paquete = vec![0xfc];
    for i in 0..80u8 {
        paquete.push(i.wrapping_mul(37).wrapping_add(19));
    }
    paquete
}

/// `decode_float` devuelve señal en coma flotante real, con resolución más fina que `1 / 32768`,
/// en lugar de cuantizar primero a `i16` y dividir después.
#[test]
fn decode_float_tiene_resolucion_sub_i16() {
    let mut dec = OpusDecoder::new(48_000, 2).expect("configuración válida");
    let paquete = paquete_celt_no_silencioso();
    let mut pcm_f = vec![0.0f32; 960 * 2];
    let n = dec
        .decode_float(&paquete, &mut pcm_f, false)
        .expect("paquete CELT válido");
    assert_eq!(n, 960);
    let con_resolucion_real = pcm_f[..n * 2]
        .iter()
        .filter(|&&s| {
            let escalada = s * ESCALA_I16;
            (escalada - escalada.round_ties_even()).abs() > UMBRAL_FRACCION
        })
        .count();
    assert!(
        con_resolucion_real > 0,
        "decode_float está cuantizado a múltiplos exactos de 1/32768"
    );
}

/// `OpusMultistreamDecoder::decode_float` conserva también la resolución real de coma flotante.
#[test]
fn multiflujo_decode_float_tiene_resolucion_sub_i16() {
    let mut dec =
        OpusMultistreamDecoder::new(48_000, 2, 1, 1, &[0, 1]).expect("configuración válida");
    let paquete = paquete_celt_no_silencioso();
    let mut pcm_f = vec![0.0f32; 960 * 2];
    let n = dec
        .decode_float(&paquete, &mut pcm_f, false)
        .expect("paquete multiflujo válido");
    assert_eq!(n, 960);
    let con_resolucion_real = pcm_f[..n * 2]
        .iter()
        .filter(|&&s| {
            let escalada = s * ESCALA_I16;
            (escalada - escalada.round_ties_even()).abs() > UMBRAL_FRACCION
        })
        .count();
    assert!(
        con_resolucion_real > 0,
        "OpusMultistreamDecoder::decode_float está cuantizado a múltiplos exactos de 1/32768"
    );
}
