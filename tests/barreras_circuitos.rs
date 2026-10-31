//! Barreras del aislamiento de circuitos por sitio, como Tor
//! Browser: dos sitios no comparten circuito ni dentro de una misma pestaña.
//! Sin red: el cliente de Arti no llega a arrancar.

use std::sync::Arc;
use wodw::configuracion::{ConfiguracionRedHttp, ConfiguracionTor};
use wodw::maestro::red::ClienteTor;

/// Ejecuta `prueba` con un cliente cuyos directorios de Arti son propios (no
/// toca los del usuario) y después los borra, comprobando que el borrado se
/// hace.
///
/// El orden importa en Windows, donde un archivo abierto no se puede borrar:
/// `dir.sqlite3` y `state.lock` siguen abiertos mientras viva el cliente o
/// cualquiera de sus clientes aislados (medido: con un `Arc` vivo, el borrado
/// falla con «os error 32»). Al salir de `prueba` se sueltan el cliente y todos
/// los `Arc` que creó; solo entonces se borra. El runtime es propio porque Arti
/// necesita uno para crear el cliente.
///
/// # Panics
/// Si no se puede crear el runtime o el cliente, si `prueba` falla o si el
/// directorio temporal no se puede borrar.
fn con_cliente(etiqueta: &str, prueba: impl FnOnce(&ClienteTor)) {
    let base =
        std::env::temp_dir().join(format!("wodw_circuitos_{etiqueta}_{}", std::process::id()));
    let tor = ConfiguracionTor {
        ruta_estado: Some(base.join("estado")),
        ruta_cache: Some(base.join("cache")),
        ..Default::default()
    };
    let runtime = tokio::runtime::Runtime::new().expect("runtime de la prueba");
    {
        let _dentro = runtime.enter();
        let cliente = ClienteTor::nuevo_sin_arranque(&tor, ConfiguracionRedHttp::default())
            .expect("cliente sin arrancar");
        prueba(&cliente);
    }
    drop(runtime);
    std::fs::remove_dir_all(&base)
        .unwrap_or_else(|e| panic!("no se pudo borrar {}: {e}", base.display()));
    assert!(!base.exists(), "queda {}", base.display());
}

const A: &str = "juhanurmihxlp77nkq76byazcldy2hlmovfu2epvl5ankdibsot4csyd.onion";
const B: &str = "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion";

#[test]
fn dos_sitios_en_la_misma_pestana_no_comparten_circuito() {
    con_cliente("sitios", |c| {
        let a = c.cliente_aislado(1, A);
        assert!(
            Arc::ptr_eq(&a, &c.cliente_aislado(1, A)),
            "el mismo sitio reutiliza el suyo"
        );
        assert!(
            !Arc::ptr_eq(&a, &c.cliente_aislado(1, B)),
            "otro sitio, otro circuito"
        );
        assert!(
            !Arc::ptr_eq(&a, &c.cliente_aislado(2, A)),
            "otra pestaña, otro circuito"
        );
    });
}

#[test]
fn el_sitio_no_distingue_mayusculas() {
    con_cliente("mayusculas", |c| {
        let a = c.cliente_aislado(1, A);
        assert!(Arc::ptr_eq(&a, &c.cliente_aislado(1, &A.to_uppercase())));
    });
}

#[test]
fn cerrar_la_pestana_y_rotar_olvidan_todos_sus_circuitos() {
    con_cliente("olvidar", |c| {
        let (a1, b1, a2) = (
            c.cliente_aislado(1, A),
            c.cliente_aislado(1, B),
            c.cliente_aislado(2, A),
        );
        c.olvidar_pestana(1);
        assert!(!Arc::ptr_eq(&a1, &c.cliente_aislado(1, A)));
        assert!(!Arc::ptr_eq(&b1, &c.cliente_aislado(1, B)));
        assert!(
            Arc::ptr_eq(&a2, &c.cliente_aislado(2, A)),
            "las demás pestañas no se tocan"
        );
        let activos = c.rotar_aislamiento();
        assert_eq!(activos, 3, "circuitos activos descartados");
        assert!(!Arc::ptr_eq(&a2, &c.cliente_aislado(2, A)));
    });
}

/// Rotar el aislamiento cuenta los circuitos de todas las pestañas y da a cada
/// una uno nuevo (antes, prueba unitaria de `cliente.rs`).
#[test]
fn rotar_renueva_el_aislamiento_de_cada_pestana() {
    con_cliente("rotar", |c| {
        let antes = c.cliente_aislado(1, "a.onion");
        assert!(Arc::ptr_eq(&antes, &c.cliente_aislado(1, "a.onion")));
        assert!(!Arc::ptr_eq(&antes, &c.cliente_aislado(2, "a.onion")));
        assert_eq!(c.rotar_aislamiento(), 2);
        assert!(!Arc::ptr_eq(&antes, &c.cliente_aislado(1, "a.onion")));
    });
}

/// La descarga usa el circuito del sitio de la URL que se pide (no el de la
/// pestaña): dos páginas de sitios distintos en la misma pestaña, distintos.
#[test]
fn la_descarga_elige_el_circuito_por_el_sitio_de_la_url() {
    con_cliente("url", |c| {
        let url = |t: &str| url::Url::parse(t).expect("url");
        let a = c
            .cliente_para_url(1, &url(&format!("http://{A}/buscar?q=x")))
            .expect("a");
        let a_otra_ruta = c
            .cliente_para_url(1, &url(&format!("http://{A}/otra")))
            .expect("a");
        let b = c
            .cliente_para_url(1, &url(&format!("https://{B}/")))
            .expect("b");
        assert!(Arc::ptr_eq(&a, &a_otra_ruta), "mismo sitio, mismo circuito");
        assert!(!Arc::ptr_eq(&a, &b), "otro sitio, otro circuito");
        assert!(Arc::ptr_eq(&a, &c.cliente_aislado(1, A)));
    });
}
