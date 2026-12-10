/* Referencia de opus_pcm_soft_clip de libopus 1.6.1 sobre una señal estéreo multitrama que supera
 * a propósito la escala completa ([-1, +1] y [-2, +2]), ejercitando picos positivos y negativos,
 * la rampa lineal inicial (special && peak_pos >= 2) y la continuidad de declip_mem entre tramas.
 *
 * Compilar contra el árbol de libopus:
 *   gcc -O2 -Wall -I opus-1.6.1/include recorte_suave.c opus-1.6.1/.libs/libopus.a -lm \
 *       -o recorte_suave
 * Su salida (./recorte_suave > tests/datos/recorte_suave.txt) la comprueba la prueba unitaria de
 * src/pcm.rs muestra a muestra.
 */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include "opus.h"

#define TRAMAS 4
#define MUESTRAS 32
#define CANALES 2

static uint32_t f32_bits(float v) {
    uint32_t b;
    __builtin_memcpy(&b, &v, sizeof(b));
    return b;
}

int main(void) {
    float mem[CANALES] = {0.0f, 0.0f};
    for (int t = 0; t < TRAMAS; t++) {
        float pcm[MUESTRAS * CANALES];
        for (int i = 0; i < MUESTRAS; i++) {
            float fase = (float)(t * MUESTRAS + i) * 0.23f;
            /* Canal 0: picos positivos/negativos que superan 1,0 y 2,0 y cruzan límites de trama. */
            pcm[2 * i] = 2.3f * sinf(fase + 0.4f);
            /* Canal 1: empieza ya por encima de 1,0 en t=0 para ejercitar el caso special. */
            pcm[2 * i + 1] = 1.6f * cosf(fase * 0.7f);
        }
        printf("trama %d %d %d\nentrada", t, MUESTRAS, CANALES);
        for (int i = 0; i < MUESTRAS * CANALES; i++) printf(" %08x", f32_bits(pcm[i]));
        opus_pcm_soft_clip(pcm, MUESTRAS, CANALES, mem);
        printf("\nsalida");
        for (int i = 0; i < MUESTRAS * CANALES; i++) printf(" %08x", f32_bits(pcm[i]));
        printf("\nmem %08x %08x\n", f32_bits(mem[0]), f32_bits(mem[1]));
    }
    return 0;
}
