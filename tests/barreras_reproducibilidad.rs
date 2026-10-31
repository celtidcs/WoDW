//! Pruebas barrera de las compilaciones reproducibles byte a byte.
//!
//! Verifica mecánicamente que las herramientas, configuraciones y documentación
//! de compilación determinista están presentes en el repositorio versionado público,
//! son coherentes y cumplen las invariantes de reproducibilidad binaria.

use std::fs;
use std::path::Path;

#[test]
fn barrera_existencia_scripts_reproducibilidad() {
    let ruta_ps1 = Path::new("documentacion/infraestructura/compilar-reproducible.ps1");
    let ruta_sh = Path::new("documentacion/infraestructura/compilar-reproducible.sh");

    assert!(
        ruta_ps1.exists(),
        "El script de PowerShell para compilación reproducible debe existir en {:?}",
        ruta_ps1
    );
    assert!(
        ruta_sh.exists(),
        "El script de Shell para compilación reproducible debe existir en {:?}",
        ruta_sh
    );

    let contenido_ps1 = fs::read_to_string(ruta_ps1).expect("leer compilar-reproducible.ps1");
    let contenido_sh = fs::read_to_string(ruta_sh).expect("leer compilar-reproducible.sh");

    assert!(
        !contenido_ps1.trim().is_empty(),
        "compilar-reproducible.ps1 no debe estar vacío"
    );
    assert!(
        !contenido_sh.trim().is_empty(),
        "compilar-reproducible.sh no debe estar vacío"
    );
}

#[test]
fn barrera_flags_deterministas_windows() {
    let ruta_ps1 = Path::new("documentacion/infraestructura/compilar-reproducible.ps1");
    let contenido = fs::read_to_string(ruta_ps1).expect("leer compilar-reproducible.ps1");

    assert!(
        contenido.contains("link-arg=/Brepro"),
        "El script de Windows debe contener el flag del enlazador /Brepro para timestamp determinista"
    );
    assert!(
        contenido.contains("link-arg=/DEBUG:NONE"),
        "El script de Windows debe contener /DEBUG:NONE para suprimir cabeceras RSDS volátiles"
    );
    assert!(
        contenido.contains("link-arg=/PDBALTPATH"),
        "El script de Windows debe contener /PDBALTPATH para suprimir rutas absolutas locales del PDB"
    );
    assert!(
        contenido.contains("--remap-path-prefix"),
        "El script de Windows debe configurar --remap-path-prefix para normalizar rutas de compilación"
    );
    assert!(
        contenido.contains("CARGO_ENCODED_RUSTFLAGS"),
        "El script de Windows debe usar CARGO_ENCODED_RUSTFLAGS para evitar fragmentación por espacios"
    );
    assert!(
        contenido.contains("=/cargo") && contenido.contains("=/target"),
        "El script de Windows debe remapear tanto las dependencias externas (CARGO_HOME) como target"
    );
}

#[test]
fn barrera_flags_deterministas_linux() {
    let ruta_sh = Path::new("documentacion/infraestructura/compilar-reproducible.sh");
    let contenido = fs::read_to_string(ruta_sh).expect("leer compilar-reproducible.sh");

    assert!(
        contenido.contains("SOURCE_DATE_EPOCH"),
        "El script de Linux debe configurar SOURCE_DATE_EPOCH para marcas de tiempo deterministas"
    );
    assert!(
        contenido.contains("--remap-path-prefix"),
        "El script de Linux debe configurar --remap-path-prefix para normalizar rutas"
    );
    assert!(
        contenido.contains("build-id"),
        "El script de Linux debe controlar build-id en el enlazador"
    );
    assert!(
        contenido.contains("CARGO_ENCODED_RUSTFLAGS"),
        "El script de Linux debe usar CARGO_ENCODED_RUSTFLAGS para evitar separación por espacios"
    );
    assert!(
        contenido.contains("=/cargo") && contenido.contains("=/target"),
        "El script de Linux debe remapear tanto las dependencias externas como target"
    );
}

#[test]
fn barrera_control_errores_y_exportacion_limpia() {
    let ruta_ps1 = Path::new("documentacion/infraestructura/compilar-reproducible.ps1");
    let contenido_ps1 = fs::read_to_string(ruta_ps1).expect("leer compilar-reproducible.ps1");

    let idx_discrepancia_ps1 = contenido_ps1
        .find("ResA.Hash -ne $ResB.Hash")
        .expect("condición de discrepancia en ps1");
    let ventana_discrepancia_ps1 = &contenido_ps1[idx_discrepancia_ps1..idx_discrepancia_ps1 + 350];
    assert!(
        ventana_discrepancia_ps1.contains("throw"),
        "El script de Windows debe usar 'throw' ante discrepancias de hash para abortar con error no cero"
    );
    assert!(
        contenido_ps1.contains("git") && contenido_ps1.contains("archive"),
        "El script de Windows debe usar 'git archive' para exportar exclusivamente el árbol rastreado"
    );

    let ruta_sh = Path::new("documentacion/infraestructura/compilar-reproducible.sh");
    let contenido_sh = fs::read_to_string(ruta_sh).expect("leer compilar-reproducible.sh");

    let idx_discrepancia_sh = contenido_sh
        .find("\"${HASH_A}\" != \"${HASH_B}\"")
        .expect("condición de discrepancia en sh");
    let ventana_discrepancia_sh = &contenido_sh[idx_discrepancia_sh..idx_discrepancia_sh + 350];
    assert!(
        ventana_discrepancia_sh.contains("exit 1"),
        "El script de Linux debe salir con código 1 ante discrepancias"
    );
    assert!(
        contenido_sh.contains("git") && contenido_sh.contains("archive"),
        "El script de Linux debe usar 'git archive' para exportar exclusivamente el árbol rastreado"
    );
}

#[test]
fn barrera_documentacion_reproducibilidad() {
    let ruta_doc = Path::new("documentacion/infraestructura/reproducibilidad.md");
    assert!(
        ruta_doc.exists(),
        "Debe existir la documentación técnica en {:?}",
        ruta_doc
    );

    let doc = fs::read_to_string(ruta_doc).expect("leer documentacion reproducibilidad");
    assert!(
        doc.contains("TimeDateStamp") && doc.contains("/Brepro"),
        "La documentación debe explicar la mitigación de TimeDateStamp con /Brepro"
    );
    assert!(
        doc.contains("RSDS") && doc.contains("/DEBUG:NONE"),
        "La documentación debe explicar la eliminación de RSDS y GUIDs con /DEBUG:NONE"
    );
    assert!(
        doc.contains("remap-path-prefix"),
        "La documentación debe explicar el remapeo de rutas absolutas"
    );
    assert!(
        doc.contains("CARGO_HOME") && doc.contains("PDBALTPATH"),
        "La documentación debe explicar el remapeo de dependencias externas y supresión de PDB"
    );
    assert!(
        !doc.contains(".gestor/"),
        "La documentación pública de infraestructura no debe citar .gestor/"
    );
}

/// La carpeta de trabajo por defecto debe estar ignorada en el repositorio público
/// (`/target/`), así que los guiones no pueden apuntar a rutas internas del proyecto.
#[test]
fn barrera_carpeta_de_trabajo_no_usa_rutas_internas() {
    for ruta in [
        "documentacion/infraestructura/compilar-reproducible.ps1",
        "documentacion/infraestructura/compilar-reproducible.sh",
    ] {
        let contenido = fs::read_to_string(ruta).expect("leer guion de compilación reproducible");
        assert!(
            !contenido.contains("material_secundario"),
            "{ruta} no debe mencionar la carpeta interna material_secundario"
        );
        assert!(
            contenido.contains("target/reproducibilidad")
                || contenido.contains("target\\reproducibilidad"),
            "{ruta} debe usar por defecto una carpeta bajo target/ (ignorada en git)"
        );
    }
}
