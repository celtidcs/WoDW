//! Un bloque que no se puede bloquear no tumba el Maestro (se sirve sin bloquear y
//! la sesión recibe un único aviso) y termina el Worker con su código propio.
//!
//! Binario aparte porque cambia la política del asignador global de todo el proceso.
#![cfg(windows)]

use wodw::seguridad::memoria_bloqueada::{
    configurar, degradado, tomar_aviso, AlAgotarCuota, AvisoBloqueo, PoliticaBloqueo,
    CODIGO_MEMORIA_NO_BLOQUEABLE,
};
use wodw::seguridad::sin_volcados::AsignadorSinVolcado;

#[global_allocator]
static ASIGNADOR: AsignadorSinVolcado = AsignadorSinVolcado;

const MIB: usize = 1024 * 1024;
/// Muy por encima de lo que el arranque del arnés ha podido bloquear: obliga a subir la cuota.
const ENORME: usize = 256 * MIB;
/// Variable con la que el padre pide al hijo ejecutar la sonda.
const VARIABLE: &str = "WODW_PRUEBA_TOPE";

fn politica(al_agotar: AlAgotarCuota) -> PoliticaBloqueo {
    PoliticaBloqueo {
        activo: true,
        tope_bytes: 0,
        al_agotar,
    }
}

/// Sonda del hijo: con tope 0, la política del Worker o la del Maestro.
#[test]
fn hijo_tope_cero() {
    let al_agotar = match std::env::var(VARIABLE).as_deref() {
        Ok("terminar") => AlAgotarCuota::Terminar,
        Ok("servir") => AlAgotarCuota::ServirSinBloquear,
        _ => return,
    };
    configurar(politica(al_agotar));
    let datos = vec![9u8; ENORME];
    assert_eq!(datos[ENORME - 1], 9);
    // Con «servir» el hijo llega aquí y sale con 0; con «terminar» no debe llegar.
}

fn lanzar_hijo(valor: &str) -> Option<i32> {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["hijo_tope_cero", "--exact", "--test-threads=1", "--quiet"])
        .env(VARIABLE, valor)
        .status()
        .unwrap()
        .code()
}

#[test]
fn en_el_worker_un_bloque_sin_bloquear_lo_termina_con_su_codigo() {
    assert_eq!(
        lanzar_hijo("terminar"),
        Some(CODIGO_MEMORIA_NO_BLOQUEABLE as i32)
    );
    // Control: la misma sonda con la política del Maestro termina bien.
    assert_eq!(lanzar_hijo("servir"), Some(0));
}

#[test]
fn en_el_maestro_un_bloque_sin_bloquear_se_sirve_y_se_avisa_una_vez() {
    configurar(politica(AlAgotarCuota::ServirSinBloquear));
    let datos = vec![4u8; ENORME];
    assert_eq!(datos[ENORME - 1], 4, "la memoria debe servirse igualmente");
    assert!(degradado(), "no se marcó el estado degradado");
    assert!(
        matches!(tomar_aviso(), Some(AvisoBloqueo::Degradado { tope_mib: 0, codigo_error }) if codigo_error != 0),
        "falta el aviso con el error del sistema"
    );
    assert_eq!(tomar_aviso(), None, "el aviso debe darse una sola vez");
}
