//! Vigila que ningún archivo de texto de la biblioteca contenga datos privados del equipo de
//! desarrollo: rutas con letra de unidad, carpetas personales, direcciones de redes privadas,
//! correos distintos del que asigna GitHub ni referencias internas. Lee los archivos desde la
//! carpeta del paquete y no necesita red.

use std::path::{Path, PathBuf};

/// Archivos y carpetas versionados de la biblioteca que revisa la prueba.
const LO_QUE_SE_VERSIONA: [&str; 12] = [
    "Cargo.toml",
    "Cargo.lock",
    "README.md",
    "mejoras.md",
    "AVISO.md",
    "LICENSE",
    "licencias",
    "src",
    "examples",
    "tests",
    "documentacion",
    "red",
];

/// Extensiones binarias de vectores o salidas de audio que no son texto.
const EXTENSIONES_BINARIAS: [&str; 4] = ["bit", "dec", "f32", "pcm"];

/// Mínimo de archivos de texto que debe revisar la prueba.
const ARCHIVOS_MINIMOS: usize = 40;

/// Único dominio de correo admitido en la biblioteca.
const DOMINIO_DE_CORREO_ADMITIDO: &str = "users.noreply.github.com";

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

/// Si el archivo tiene extensión binaria de audio.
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

/// Si el texto contiene una carpeta personal o una dirección IP de red privada.
fn tiene_ruta_personal_o_red_privada(texto: &str) -> bool {
    let formas = [
        format!("{0}home{0}", '/'),
        format!("{0}users{0}", '/'),
        format!("{0}users{0}", '\\'),
        format!("{}.{}.", 192, 168),
    ];
    formas.iter().any(|forma| texto.contains(forma.as_str()))
}

/// Correos del texto cuyo dominio no es el admitido.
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

/// Términos internos de desarrollo o herramientas que nunca deben viajar en la biblioteca.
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
        concat!("material_", "secundario"),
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
fn la_biblioteca_no_contiene_datos_privados() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !raiz.join("fragmentos-privados.txt").exists(),
        "la lista privada no puede ir dentro de la biblioteca"
    );
    let mut archivos = Vec::new();
    for nombre in LO_QUE_SE_VERSIONA {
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
        for termino in terminos_internos_encontrados(&minusculas) {
            hallazgos.push(format!("{relativa}: término interno ({termino})"));
        }
    }

    assert!(
        hallazgos.is_empty(),
        "se encontraron datos privados o internos en la biblioteca:\n{}",
        hallazgos.join("\n")
    );
}
