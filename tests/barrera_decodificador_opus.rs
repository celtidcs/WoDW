//! Barrera del decodificador Opus. `opus-decoder` 0.1.1, tal como se publica en crates.io, escribe
//! registros de depuración en rutas fijas del ordenador de su autor; `copus_decoder`, que WoDW usa
//! en su lugar, no los tiene. Si los ejecutables vuelven a contener esas rutas (porque se volvió a
//! la versión de crates.io sin corregir), el audio Opus vuelve a intentar escribir en disco.

/// Cadenas que solo aparecen en los bloques de depuración quitados.
const RASTROS: [&str; 3] = ["debug-bea564", "debug-9a4e1c", "/Users/tadeusz"];

/// `true` si `aguja` (ASCII) aparece en `datos`. Se busca en el texto con los bytes no UTF-8
/// sustituidos (no alteran una aguja ASCII) para usar la búsqueda de la biblioteca estándar, que
/// viene optimizada: una búsqueda propia byte a byte tarda más de un minuto en los ejecutables de
/// depuración.
fn contiene(datos: &[u8], aguja: &str) -> bool {
    String::from_utf8_lossy(datos).contains(aguja)
}

#[test]
fn la_busqueda_encuentra_una_cadena_conocida() {
    // Calibración de la medida: la misma búsqueda sí encuentra la cadena cuando está.
    let mut datos = vec![0u8; 64];
    datos.extend_from_slice(b"/Users/tadeusz/Opus/Rasopus/.cursor/debug-bea564.log");
    datos.extend_from_slice(&[0xff; 16]);
    for rastro in RASTROS.iter().filter(|r| !r.contains("9a4e1c")) {
        assert!(contiene(&datos, rastro), "{rastro}");
    }
    assert!(!contiene(&datos, "debug-9a4e1c"));
}

#[test]
fn los_ejecutables_no_contienen_los_registros_de_depuracion_de_opus_decoder() {
    for ejecutable in [
        env!("CARGO_BIN_EXE_wodw-worker"),
        env!("CARGO_BIN_EXE_wodw"),
    ] {
        let datos = std::fs::read(ejecutable).unwrap();
        for rastro in RASTROS {
            assert!(
                !contiene(&datos, rastro),
                "{ejecutable} contiene «{rastro}»: se ha vuelto a opus-decoder sin corregir en vez de copus_decoder"
            );
        }
    }
}
