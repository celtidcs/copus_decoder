//! Vigila que ningún archivo de texto del repositorio público contenga datos privados del equipo
//! de desarrollo, rutas locales, direcciones de redes privadas ni correos distintos del que asigna
//! GitHub. Lee los archivos desde la carpeta del paquete y no necesita red.

use std::path::{Path, PathBuf};

/// Archivos y carpetas públicos que revisa la prueba. El parche histórico contra el paquete
/// original (`parches/`) y `.gitignore` quedan aparte porque el primero reproduce textualmente las
/// rutas olvidadas en `opus-decoder 0.1.1` y el segundo no forma parte del crate publicado.
const LO_QUE_SE_REVISA: [&str; 12] = [
    "Cargo.toml",
    "Cargo.lock",
    "README.md",
    "AVISO.md",
    "LICENSE",
    "licencias",
    "src",
    "tests",
    "documentacion",
    "red",
    "fuzz/Cargo.toml",
    "fuzz/fuzz_targets",
];

/// Extensiones binarias de vectores o salidas de audio que no son texto.
const EXTENSIONES_BINARIAS: [&str; 4] = ["bit", "dec", "f32", "pcm"];

/// Mínimo de archivos de texto que debe encontrar la prueba para garantizar que revisa el paquete.
const ARCHIVOS_MINIMOS: usize = 40;

/// Único dominio de correo admitido en los archivos del repositorio.
const DOMINIO_DE_CORREO_ADMITIDO: &str = "users.noreply.github.com";

/// Cita histórica del fallo original de `opus-decoder 0.1.1` que documentan `README.md` y
/// `documentacion/historial-de-cambios.md` (ruta de la máquina del autor original, no propia).
const CITA_FALLO_ORIGINAL: &str = "/users/tadeusz/opus/rasopus/.cursor/";

/// Recorre una carpeta entera reuniendo los archivos de texto.
fn archivos_de(carpeta: &Path, encontrados: &mut Vec<PathBuf>) {
    let Ok(entradas) = std::fs::read_dir(carpeta) else {
        return;
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if ruta.is_dir() {
            archivos_de(&ruta, encontrados);
        } else if !es_binario(&ruta) {
            encontrados.push(ruta);
        }
    }
}

/// Si el archivo tiene una extensión binaria de pruebas de audio.
fn es_binario(ruta: &Path) -> bool {
    ruta.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONES_BINARIAS.contains(&e))
}

/// Si el texto contiene una ruta con letra de unidad: una letra suelta, dos puntos y una barra.
fn tiene_letra_de_unidad(texto: &str) -> bool {
    let letras: Vec<char> = texto.chars().collect();
    letras.windows(3).enumerate().any(|(i, trozo)| {
        let suelta = i == 0 || !letras[i - 1].is_alphanumeric();
        suelta
            && trozo[0].is_ascii_alphabetic()
            && trozo[1] == ':'
            && matches!(trozo[2], '/' | '\\')
    })
}

/// Si el texto contiene una carpeta personal o una dirección IP de red privada. Las formas se
/// componen en ejecución para que este archivo no las contenga literalmente.
fn tiene_ruta_personal_o_red_privada(texto: &str) -> bool {
    let depurado = texto.replace(CITA_FALLO_ORIGINAL, "");
    let formas = [
        format!("{0}home{0}", '/'),
        format!("{0}users{0}", '/'),
        format!("{0}users{0}", '\\'),
        format!("{}.{}.", 192, 168),
    ];
    formas.iter().any(|forma| depurado.contains(forma.as_str()))
}

/// Correos presentes en el texto cuyo dominio no es el admitido.
fn correos_no_admitidos(texto: &str) -> Vec<String> {
    let de_correo = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+');
    let mut correos = Vec::new();
    for (posicion, _) in texto.match_indices('@') {
        let antes: String = texto[..posicion]
            .chars()
            .rev()
            .take_while(|c| de_correo(*c))
            .collect();
        let despues: String = texto[posicion + 1..]
            .chars()
            .take_while(|c| de_correo(*c))
            .collect();
        let despues = despues.trim_end_matches('.');
        if !antes.is_empty() && despues.contains('.') && despues != DOMINIO_DE_CORREO_ADMITIDO {
            correos.push(format!(
                "{}@{despues}",
                antes.chars().rev().collect::<String>()
            ));
        }
    }
    correos
}

/// Retira únicamente el apartado sobre el autor de `README.md`, que se incluye a propósito en los
/// repositorios publicados, manteniendo el resto del archivo bajo vigilancia.
fn retirar_bloque_sobre_autor(texto: &str) -> String {
    let inicio = concat!("sobre ", "celti", "lander");
    let fin = "por qué existe esta copia";
    match (texto.find(inicio), texto.find(fin)) {
        (Some(i), Some(j)) if i < j => format!("{}{}", &texto[..i], &texto[j..]),
        _ => texto.to_string(),
    }
}

/// Términos internos de desarrollo o herramientas de gestión que no deben aparecer en lo público.
fn terminos_internos_encontrados(texto: &str) -> Vec<String> {
    let terminos = [
        concat!("clau", "de"),
        concat!("co", "dex"),
        concat!("gem", "ini"),
        concat!("anti", "gravity"),
        concat!("chat", "gpt"),
        concat!("celti", "lander"),
        concat!(".ges", "tor"),
        concat!("celti", "nas"),
        concat!("true", "pruebas"),
    ];
    let pegado = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut hallados = Vec::new();
    for termino in terminos {
        let aparece = texto.match_indices(termino).any(|(pos, _)| {
            let antes = texto[..pos].chars().next_back();
            let despues = texto[pos + termino.len()..].chars().next();
            let primera = termino.chars().next();
            let ultima = termino.chars().next_back();
            !(pegado(primera) && pegado(antes)) && !(pegado(ultima) && pegado(despues))
        });
        if aparece {
            hallados.push(termino.to_string());
        }
    }
    hallados
}

#[test]
fn el_repositorio_publico_no_contiene_datos_privados_ni_internos() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut archivos = Vec::new();
    for nombre in LO_QUE_SE_REVISA {
        let ruta = raiz.join(nombre);
        if ruta.is_dir() {
            archivos_de(&ruta, &mut archivos);
        } else if ruta.is_file() {
            archivos.push(ruta);
        }
    }
    assert!(
        archivos.len() >= ARCHIVOS_MINIMOS,
        "solo se revisaron {} archivos, menos del mínimo {ARCHIVOS_MINIMOS}",
        archivos.len()
    );

    let mut hallazgos = Vec::new();
    for ruta in &archivos {
        let Ok(contenido) = std::fs::read_to_string(ruta) else {
            continue;
        };
        let minusculas = contenido.to_lowercase();
        let relativa = ruta.strip_prefix(raiz).unwrap_or(ruta).display();

        if tiene_letra_de_unidad(&minusculas) {
            hallazgos.push(format!("{relativa}: ruta con letra de unidad"));
        }
        if tiene_ruta_personal_o_red_privada(&minusculas) {
            hallazgos.push(format!("{relativa}: ruta personal o IP privada"));
        }
        for correo in correos_no_admitidos(&minusculas) {
            hallazgos.push(format!("{relativa}: correo no admitido ({correo})"));
        }
        let es_readme = ruta.file_name().is_some_and(|n| n == "README.md");
        let texto_para_internos = if es_readme {
            retirar_bloque_sobre_autor(&minusculas)
        } else {
            minusculas.clone()
        };
        for termino in terminos_internos_encontrados(&texto_para_internos) {
            hallazgos.push(format!("{relativa}: término interno ({termino})"));
        }
    }

    assert!(
        hallazgos.is_empty(),
        "se encontraron datos privados o internos en archivos públicos:\n{}",
        hallazgos.join("\n")
    );
}
