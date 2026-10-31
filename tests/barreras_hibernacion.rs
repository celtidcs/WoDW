//! Aviso de hibernación.
//!
//! El bloqueo de memoria no cubre la hibernación. Estas barreras vigilan la decisión (tablas de
//! Windows y Linux), el lado seguro («no comprobada» avisa), el camino del aviso (una vez por
//! sesión y solo con el bloqueo activo), el texto con las dos órdenes y el cableado: el Maestro
//! prepara el aviso al arrancar, la ventana lo anota y el Worker no lee nada.

use wodw::seguridad::hibernacion::{
    decidir_hibernacion_linux, decidir_hibernacion_windows, preparar_aviso, tomar_aviso,
    CapacidadesEnergia, Hibernacion,
};
use wodw::seguridad::memoria_bloqueada::Intercambio;
use wodw::ui::textos::{
    anotacion_hibernacion, ORDEN_DESACTIVAR_HIBERNACION_LINUX,
    ORDEN_DESACTIVAR_HIBERNACION_WINDOWS, SITUACION_HIBERNACION_NO_COMPROBADA,
    SITUACION_NO_PUEDE_HIBERNAR, SITUACION_PUEDE_HIBERNAR,
};

/// Contenido típico de `/sys/power/state` en un núcleo que admite hibernar.
const ESTADO_CON_DISCO: &str = "freeze mem disk\n";
/// El mismo sin hibernación.
const ESTADO_SIN_DISCO: &str = "freeze mem\n";

#[test]
fn linux_decide_por_disk_y_por_intercambio_en_disco() {
    let casos = [
        (
            Some(ESTADO_CON_DISCO),
            Intercambio::EnDisco,
            Hibernacion::Posible,
        ),
        (
            Some(ESTADO_CON_DISCO),
            Intercambio::SoloZram,
            Hibernacion::NoPosible,
        ),
        (
            Some(ESTADO_CON_DISCO),
            Intercambio::Ninguno,
            Hibernacion::NoPosible,
        ),
        (
            Some(ESTADO_SIN_DISCO),
            Intercambio::EnDisco,
            Hibernacion::NoPosible,
        ),
        (
            Some("freeze mem disks\n"),
            Intercambio::EnDisco,
            Hibernacion::NoPosible,
        ),
        (None, Intercambio::EnDisco, Hibernacion::NoComprobada),
        (None, Intercambio::Ninguno, Hibernacion::NoComprobada),
    ];
    for (estado, intercambio, esperado) in casos {
        assert_eq!(
            decidir_hibernacion_linux(estado, intercambio),
            esperado,
            "estado {estado:?}, intercambio {intercambio:?}"
        );
    }
}

#[test]
fn windows_decide_por_s4_y_archivo_de_hibernacion() {
    let capacidades = |estado_s4, archivo_hibernacion| {
        Some(CapacidadesEnergia {
            estado_s4,
            archivo_hibernacion,
        })
    };
    let casos = [
        (capacidades(true, true), Hibernacion::Posible),
        (capacidades(true, false), Hibernacion::NoPosible),
        (capacidades(false, true), Hibernacion::NoPosible),
        (capacidades(false, false), Hibernacion::NoPosible),
        (None, Hibernacion::NoComprobada),
    ];
    for (entrada, esperado) in casos {
        assert_eq!(
            decidir_hibernacion_windows(entrada),
            esperado,
            "entrada {entrada:?}"
        );
    }
}

#[test]
fn no_comprobada_avisa_como_posible() {
    assert!(Hibernacion::Posible.exige_aviso());
    assert!(
        Hibernacion::NoComprobada.exige_aviso(),
        "lado seguro: lo que no se puede comprobar también avisa"
    );
    assert!(!Hibernacion::NoPosible.exige_aviso());
}

/// Un solo caso de prueba para todo el camino: el aviso pendiente es estado global del proceso
/// y las pruebas de un binario corren en paralelo.
#[test]
fn el_aviso_sale_una_vez_y_solo_con_el_bloqueo_activo() {
    assert_eq!(tomar_aviso(), None, "sin preparar no hay aviso");

    preparar_aviso(true, Hibernacion::Posible);
    assert_eq!(tomar_aviso(), Some(Hibernacion::Posible));
    assert_eq!(tomar_aviso(), None, "una sola vez por sesión");

    preparar_aviso(true, Hibernacion::NoComprobada);
    assert_eq!(tomar_aviso(), Some(Hibernacion::NoComprobada));

    preparar_aviso(true, Hibernacion::NoPosible);
    assert_eq!(tomar_aviso(), None, "sin hibernación posible, ningún aviso");

    preparar_aviso(false, Hibernacion::Posible);
    assert_eq!(tomar_aviso(), None, "sin bloqueo de memoria, ningún aviso");
}

#[test]
fn el_aviso_dice_como_desactivar_la_hibernacion_en_los_dos_sistemas() {
    assert_eq!(
        ORDEN_DESACTIVAR_HIBERNACION_WINDOWS,
        "powercfg /hibernate off"
    );
    assert_eq!(
        ORDEN_DESACTIVAR_HIBERNACION_LINUX,
        "systemctl mask hibernate.target hybrid-sleep.target suspend-then-hibernate.target"
    );
    for hibernacion in [Hibernacion::Posible, Hibernacion::NoComprobada] {
        let texto = anotacion_hibernacion(hibernacion);
        assert!(
            texto.contains(ORDEN_DESACTIVAR_HIBERNACION_WINDOWS),
            "{texto}"
        );
        assert!(
            texto.contains(ORDEN_DESACTIVAR_HIBERNACION_LINUX),
            "{texto}"
        );
        assert!(
            !texto.contains("  "),
            "espacios dobles en el aviso: {texto:?}"
        );
    }
    assert_ne!(
        anotacion_hibernacion(Hibernacion::Posible),
        anotacion_hibernacion(Hibernacion::NoComprobada),
        "el aviso distingue «puede hibernar» de «no comprobado»"
    );
}

/// Cada aviso dice su situación y no la del otro, y las dos frases son distintas
/// (así también se nota si se intercambian en el `match`).
#[test]
fn cada_aviso_dice_su_situacion() {
    assert_ne!(
        SITUACION_PUEDE_HIBERNAR,
        SITUACION_HIBERNACION_NO_COMPROBADA
    );
    let posible = anotacion_hibernacion(Hibernacion::Posible);
    assert!(posible.contains(SITUACION_PUEDE_HIBERNAR), "{posible}");
    assert!(
        !posible.contains(SITUACION_HIBERNACION_NO_COMPROBADA),
        "{posible}"
    );
    let no_comprobada = anotacion_hibernacion(Hibernacion::NoComprobada);
    assert!(
        no_comprobada.contains(SITUACION_HIBERNACION_NO_COMPROBADA),
        "{no_comprobada}"
    );
    assert!(
        !no_comprobada.contains(SITUACION_PUEDE_HIBERNAR),
        "{no_comprobada}"
    );
}

/// Las barreras de arriba usan las constantes, así que no notarían que una frase pasara
/// a decir lo contrario. Aquí se fija lo que dice cada situación.
#[test]
fn las_situaciones_dicen_lo_que_significan() {
    assert_eq!(SITUACION_PUEDE_HIBERNAR, "El equipo puede hibernar.");
    assert_eq!(
        SITUACION_HIBERNACION_NO_COMPROBADA,
        "No se ha podido comprobar si el equipo puede hibernar."
    );
    assert_eq!(SITUACION_NO_PUEDE_HIBERNAR, "El equipo no puede hibernar.");
}

/// Texto de un archivo del proyecto, con saltos de línea normalizados.
fn fuente(ruta: &str) -> String {
    std::fs::read_to_string(format!("{}/{ruta}", env!("CARGO_MANIFEST_DIR")))
        .unwrap_or_else(|e| panic!("no se pudo leer {ruta}: {e}"))
        .replace("\r\n", "\n")
}

/// Llamada exacta con la que el Maestro prepara el aviso al arrancar.
const PREPARACION_MAESTRO: &str = "hibernacion::preparar_aviso(\n        cfg.seguridad.bloquear_memoria,\n        hibernacion::hibernacion_actual(),\n    );";

#[test]
fn el_maestro_prepara_el_aviso_y_la_ventana_lo_anota() {
    let main = fuente("src/main.rs");
    let preparacion = main
        .find(PREPARACION_MAESTRO)
        .expect("el Maestro no prepara el aviso de hibernación con la configuración");
    let apertura = main
        .find("eframe::run_native(")
        .expect("no se encuentra la apertura de la ventana");
    assert!(
        preparacion < apertura,
        "el aviso se prepara antes de abrir la ventana"
    );

    assert!(
        fuente("src/ui/app/anotaciones.rs").contains("hibernacion::tomar_aviso()"),
        "la ventana no toma el aviso de hibernación"
    );
    assert!(
        fuente("src/ui/app/dibujo.rs").contains("self.anotar_hibernacion();"),
        "el dibujo de cada fotograma no anota el aviso de hibernación"
    );
}

/// El aviso va al registro en la categoría Memoria (informativo), no en otra.
#[test]
fn el_aviso_se_anota_en_la_categoria_memoria() {
    let anotaciones = fuente("src/ui/app/anotaciones.rs");
    let inicio = anotaciones
        .find("fn anotar_hibernacion(")
        .expect("no se encuentra anotar_hibernacion");
    let cuerpo = &anotaciones[inicio..];
    let fin = cuerpo.find("\n    }\n").expect("fin de anotar_hibernacion");
    let cuerpo = &cuerpo[..fin];
    let categorias: Vec<&str> = cuerpo
        .match_indices("CategoriaRegistro::")
        .map(|(i, _)| {
            cuerpo[i..]
                .split(|c: char| c == ',' || c.is_whitespace())
                .next()
                .unwrap_or_default()
        })
        .collect();
    assert_eq!(
        categorias,
        ["CategoriaRegistro::Memoria"],
        "el aviso de hibernación se anota en Memoria y solo en Memoria"
    );
}

/// Rutas relativas de los `.rs` bajo `carpeta`, recursivamente.
fn archivos_rust(carpeta: &str) -> Vec<String> {
    let raiz = format!("{}/{carpeta}", env!("CARGO_MANIFEST_DIR"));
    let mut pendientes = vec![std::path::PathBuf::from(raiz)];
    let mut archivos = Vec::new();
    while let Some(ruta) = pendientes.pop() {
        for entrada in std::fs::read_dir(&ruta).expect("carpeta legible") {
            let ruta = entrada.expect("entrada legible").path();
            if ruta.is_dir() {
                pendientes.push(ruta);
            } else if ruta.extension().is_some_and(|e| e == "rs") {
                let relativa = ruta
                    .strip_prefix(env!("CARGO_MANIFEST_DIR"))
                    .expect("dentro del proyecto");
                archivos.push(
                    relativa
                        .to_string_lossy()
                        .trim_start_matches(['/', '\\'])
                        .to_string(),
                );
            }
        }
    }
    archivos
}

#[test]
fn el_worker_no_comprueba_la_hibernacion() {
    let mut worker = archivos_rust("src/worker");
    assert!(!worker.is_empty(), "calibración: src/worker tiene archivos");
    worker.push("src/bin/wodw-worker.rs".to_string());
    for ruta in worker {
        assert!(
            !fuente(&ruta).contains("hibernacion"),
            "{ruta} menciona la hibernación: la comprobación es solo del Maestro"
        );
    }
}
