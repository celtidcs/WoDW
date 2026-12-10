//! Pruebas de la inspección: la lógica pura de cada pieza y una sesión entera sobre una
//! aplicación de prueba mínima.

use crate::peticion::{leer_peticion, Destino, Orden};
use crate::{
    bucle, eventos, png, rutas, AplicacionInspeccionable, CodigoDeFallo, Fallo, Sesion,
    UltimoFotograma,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Pantalla de las sesiones de prueba, en puntos.
const PANTALLA: egui::Vec2 = egui::vec2(800.0, 600.0);

/// Dónde pinta la aplicación de prueba su rectángulo de color.
const RECT_PINTADO: egui::Rect =
    egui::Rect::from_min_max(egui::pos2(300.0, 300.0), egui::pos2(400.0, 360.0));

/// El color de ese rectángulo, distinto del fondo de cualquier tema.
const COLOR_PINTADO: egui::Color32 = egui::Color32::from_rgb(200, 30, 40);

/// Dónde está el campo de texto de la aplicación de prueba.
const RECT_DEL_CAMPO: egui::Rect =
    egui::Rect::from_min_max(egui::pos2(20.0, 200.0), egui::pos2(220.0, 230.0));

/// La zona que se puede arrastrar en la aplicación de prueba.
const RECT_DE_ARRASTRE: egui::Rect =
    egui::Rect::from_min_max(egui::pos2(20.0, 420.0), egui::pos2(500.0, 480.0));

/// Rótulo del botón de la aplicación de prueba.
const ROTULO_DEL_BOTON: &str = "Pulsar";

/// Texto emergente del botón de la aplicación de prueba.
const TEXTO_EMERGENTE: &str = "Ayuda emergente";

/// Aplicación mínima con un control de cada clase, que cuenta lo que le pasa.
#[derive(Default)]
struct AppDePrueba {
    pulsaciones: u32,
    dobles: u32,
    atajos: u32,
    arrastrado: egui::Vec2,
    texto: String,
    trabajos: u32,
}

impl AplicacionInspeccionable for AppDePrueba {
    fn fotograma(&mut self, ui: &mut egui::Ui) {
        self.trabajos = self.trabajos.saturating_sub(1);
        egui::CentralPanel::default().show(ui, |ui| {
            let boton = ui
                .add(egui::Button::new(ROTULO_DEL_BOTON))
                .on_hover_ui(|ui| {
                    ui.add(egui::Label::new(TEXTO_EMERGENTE));
                });
            if boton.clicked() {
                self.pulsaciones += 1;
            }
            if boton.double_clicked() {
                self.dobles += 1;
            }
            ui.put(RECT_DEL_CAMPO, egui::TextEdit::singleline(&mut self.texto));
            let zona = ui.allocate_rect(RECT_DE_ARRASTRE, egui::Sense::drag());
            if zona.dragged() {
                self.arrastrado += zona.drag_delta();
            }
            ui.painter().rect_filled(RECT_PINTADO, 0.0, COLOR_PINTADO);
            if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S)) {
                self.atajos += 1;
            }
        });
    }

    fn estado_propio(&self, _ultimo: &UltimoFotograma) -> Value {
        json!({ "pulsaciones": self.pulsaciones, "texto": self.texto })
    }

    fn accion_propia(&mut self, nombre: &str, _datos: &Value) -> Option<Result<Value, Fallo>> {
        match nombre {
            "trabajar" => {
                self.trabajos = 3;
                Some(Ok(json!({ "empezado": true })))
            }
            "rechazar" => Some(Err(Fallo::nuevo(CodigoDeFallo::AccionRechazada, "no"))),
            _ => None,
        }
    }

    fn trabajos_pendientes(&self) -> bool {
        self.trabajos > 0
    }
}

/// Una sesión sobre la aplicación de prueba, sin carpeta.
fn sesion_de_prueba() -> Sesion<AppDePrueba> {
    Sesion::nueva(
        egui::Context::default(),
        AppDePrueba::default(),
        PANTALLA,
        None,
    )
}

/// Atiende una petición y exige que salga bien.
fn pedir<A: AplicacionInspeccionable>(sesion: &mut Sesion<A>, peticion: Value) -> Value {
    let respuesta = sesion.atender(&peticion.to_string());
    assert_eq!(respuesta["ok"], true, "falló {peticion}: {respuesta}");
    respuesta
}

/// El código de fallo de una respuesta.
fn codigo(respuesta: &Value) -> &str {
    respuesta["error"]["codigo"]
        .as_str()
        .unwrap_or("sin código")
}

/// Carpeta temporal propia de una prueba, retirada al terminar.
struct CarpetaDePrueba(std::path::PathBuf);

impl CarpetaDePrueba {
    fn nueva() -> Self {
        static SIGUIENTE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let numero = SIGUIENTE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let instante = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|desde| desde.as_nanos())
            .unwrap_or_default();
        let ruta = std::env::temp_dir().join(format!(
            "inspeccion_egui_{}_{numero}_{instante}",
            std::process::id()
        ));
        std::fs::create_dir_all(&ruta).expect("crear la carpeta de prueba");
        Self(ruta)
    }
}

impl Drop for CarpetaDePrueba {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Un clic se lee con su destino y su botón; la referencia se conserva.
#[test]
fn una_peticion_de_clic_se_lee_con_su_destino() {
    let leida = leer_peticion(r#"{"accion":"clic","etiqueta":"Guardar","referencia":7}"#)
        .expect("petición válida");
    assert_eq!(leida.referencia, Some(json!(7)));
    assert_eq!(
        leida.orden,
        Orden::Clic {
            destino: Destino::Etiqueta("Guardar".to_string()),
            boton: egui::PointerButton::Primary,
            veces: 1,
        }
    );
    let doble = leer_peticion(r#"{"accion":"doble_clic","x":10,"y":20.5}"#).expect("doble clic");
    assert_eq!(
        doble.orden,
        Orden::Clic {
            destino: Destino::Punto(egui::pos2(10.0, 20.5)),
            boton: egui::PointerButton::Primary,
            veces: 2,
        }
    );
    let tecla =
        leer_peticion(r#"{"accion":"tecla","tecla":"S","modificadores":["ctrl"]}"#).expect("tecla");
    let Orden::Tecla {
        tecla,
        modificadores,
    } = tecla.orden
    else {
        panic!("no es una tecla: {:?}", tecla.orden);
    };
    assert_eq!(tecla, egui::Key::S);
    assert!(modificadores.ctrl && modificadores.command && !modificadores.shift);
}

/// Lo mal formado se rechaza con un código estable, sin pánico.
#[test]
fn las_peticiones_mal_formadas_dan_su_codigo() {
    let casos = [
        ("esto no es json", CodigoDeFallo::PeticionMalFormada),
        ("[1,2]", CodigoDeFallo::PeticionMalFormada),
        (r#"{"sin":"accion"}"#, CodigoDeFallo::PeticionMalFormada),
        (r#"{"accion":"clic"}"#, CodigoDeFallo::DestinoNoValido),
        (
            r#"{"accion":"clic","x":1,"y":2,"id":3}"#,
            CodigoDeFallo::DestinoNoValido,
        ),
        (
            r#"{"accion":"tecla","tecla":"NoExiste"}"#,
            CodigoDeFallo::TeclaDesconocida,
        ),
        (
            r#"{"accion":"tecla","tecla":"A","modificadores":["hiper"]}"#,
            CodigoDeFallo::ModificadorDesconocido,
        ),
        (
            r#"{"accion":"esperar","segundos":-1}"#,
            CodigoDeFallo::ValorFueraDeRango,
        ),
        (
            r#"{"accion":"tamano_pantalla","ancho":10,"alto":600}"#,
            CodigoDeFallo::ValorFueraDeRango,
        ),
        (
            r#"{"accion":"avanzar","fotogramas":0}"#,
            CodigoDeFallo::ValorFueraDeRango,
        ),
    ];
    for (linea, esperado) in casos {
        let fallo = leer_peticion(linea).expect_err(linea);
        assert_eq!(fallo.codigo(), esperado, "{linea}");
    }
}

/// Un clic son cinco fotogramas: mover, esperar, pulsar, soltar y uno más para ver el efecto.
#[test]
fn un_clic_son_cinco_fotogramas_con_pulsar_y_soltar() {
    let punto = egui::pos2(5.0, 6.0);
    let fotogramas = eventos::clic(punto, egui::PointerButton::Primary, 1);
    assert_eq!(fotogramas.len(), 5);
    assert_eq!(fotogramas[0], vec![egui::Event::PointerMoved(punto)]);
    assert!(fotogramas[1].is_empty());
    assert!(matches!(
        fotogramas[2].as_slice(),
        [egui::Event::PointerButton { pressed: true, pos, .. }] if *pos == punto
    ));
    assert!(matches!(
        fotogramas[3].as_slice(),
        [egui::Event::PointerButton { pressed: false, pos, .. }] if *pos == punto
    ));
    assert!(fotogramas[4].is_empty());
    assert_eq!(
        eventos::clic(punto, egui::PointerButton::Primary, 2).len(),
        7
    );
}

/// El clic por etiqueta pulsa el botón de verdad, y el doble clic llega como doble.
#[test]
fn el_clic_por_etiqueta_pulsa_el_boton() {
    let mut sesion = sesion_de_prueba();
    let estado = pedir(&mut sesion, json!({"accion":"estado"}));
    let nodos = estado["estado"]["accesibilidad"]["nodos"]
        .as_array()
        .expect("nodos")
        .clone();
    let boton = nodos
        .iter()
        .find(|nodo| nodo["etiqueta"] == ROTULO_DEL_BOTON)
        .expect("el botón está en el árbol de accesibilidad");
    assert_eq!(boton["rol"], "Button");

    pedir(
        &mut sesion,
        json!({"accion":"clic","etiqueta":ROTULO_DEL_BOTON}),
    );
    assert_eq!(sesion.app().pulsaciones, 1);
    pedir(&mut sesion, json!({"accion":"clic","id":boton["id"]}));
    assert_eq!(sesion.app().pulsaciones, 2);
    pedir(
        &mut sesion,
        json!({"accion":"doble_clic","etiqueta_contiene":"Puls"}),
    );
    assert_eq!(sesion.app().dobles, 1);
}

/// Un atajo con Ctrl llega con su modificador, y sin él no cuenta.
#[test]
fn la_tecla_lleva_sus_modificadores() {
    let mut sesion = sesion_de_prueba();
    pedir(&mut sesion, json!({"accion":"tecla","tecla":"S"}));
    assert_eq!(sesion.app().atajos, 0);
    pedir(
        &mut sesion,
        json!({"accion":"tecla","tecla":"S","modificadores":["ctrl"]}),
    );
    assert_eq!(sesion.app().atajos, 1);
}

/// Pulsar un campo y escribir deja el texto en el campo.
#[test]
fn escribir_tras_pulsar_el_campo_lo_rellena() {
    let mut sesion = sesion_de_prueba();
    let centro = RECT_DEL_CAMPO.center();
    pedir(
        &mut sesion,
        json!({"accion":"clic","x":centro.x,"y":centro.y}),
    );
    pedir(&mut sesion, json!({"accion":"escribir","texto":"hola"}));
    assert_eq!(sesion.app().texto, "hola");
}

/// Arrastrar mueve lo arrastrado lo que se movió el puntero.
#[test]
fn arrastrar_desplaza_lo_que_se_arrastra() {
    let mut sesion = sesion_de_prueba();
    let y = RECT_DE_ARRASTRE.center().y;
    pedir(
        &mut sesion,
        json!({"accion":"arrastrar","desde":{"x":60.0,"y":y},"hasta":{"x":260.0,"y":y},"pasos":8}),
    );
    let movido = sesion.app().arrastrado;
    assert!(
        movido.x > 150.0 && movido.x <= 200.5,
        "arrastrado {movido:?}"
    );
    assert!(movido.y.abs() < 0.5, "arrastrado {movido:?}");
}

/// Pasar por encima del botón el tiempo suficiente muestra su texto emergente.
#[test]
fn pasar_por_encima_muestra_el_texto_emergente() {
    let mut sesion = sesion_de_prueba();
    let antes = pedir(&mut sesion, json!({"accion":"estado"}));
    assert!(!antes["estado"]["emergentes"]
        .to_string()
        .contains(TEXTO_EMERGENTE));
    let despues = pedir(
        &mut sesion,
        json!({"accion":"pasar_por_encima","etiqueta":ROTULO_DEL_BOTON}),
    );
    let emergentes = despues["estado"]["emergentes"].to_string();
    assert!(
        emergentes.contains(TEXTO_EMERGENTE),
        "emergentes: {emergentes}"
    );
}

/// La captura pinta el rectángulo con su color exacto, y el fondo con otro.
#[test]
fn la_captura_da_el_color_del_rectangulo() {
    let sesion = sesion_de_prueba();
    let imagen = sesion.imagen_de_la_pantalla();
    assert_eq!(imagen.ancho(), PANTALLA.x as usize);
    assert_eq!(imagen.alto(), PANTALLA.y as usize);
    let centro = RECT_PINTADO.center();
    assert_eq!(
        imagen.pixel(centro.x as usize, centro.y as usize),
        Some(COLOR_PINTADO)
    );
    let esquina = RECT_PINTADO.min + egui::vec2(2.0, 2.0);
    assert_eq!(
        imagen.pixel(esquina.x as usize, esquina.y as usize),
        Some(COLOR_PINTADO)
    );
    let fuera = RECT_PINTADO.max + egui::vec2(20.0, 20.0);
    assert_ne!(
        imagen.pixel(fuera.x as usize, fuera.y as usize),
        Some(COLOR_PINTADO)
    );
}

/// El muestreo de texturas interpola bilinealmente con filtrado lineal y respeta `Nearest`.
#[test]
fn el_muestreo_bilineal_interpola_entre_texels_y_respeta_nearest() {
    let mut lineal = crate::texturas::Imagen::lisa_con_opciones(
        2,
        2,
        egui::Color32::TRANSPARENT,
        egui::TextureOptions::LINEAR,
    );
    lineal.poner(0, 0, egui::Color32::from_rgba_premultiplied(200, 0, 0, 255));
    lineal.poner(1, 0, egui::Color32::from_rgba_premultiplied(0, 0, 200, 255));
    lineal.poner(0, 1, egui::Color32::from_rgba_premultiplied(0, 200, 0, 255));
    lineal.poner(
        1,
        1,
        egui::Color32::from_rgba_premultiplied(200, 200, 200, 255),
    );

    // En el centro exacto de la textura 2x2 se promedian por igual los cuatro texels.
    let centro = crate::captura::muestra(&lineal, 0.5, 0.5);
    assert_eq!(centro, [100.0, 100.0, 100.0, 255.0]);

    // A mitad de la fila superior se promedian (0,0) y (1,0).
    let fila_arriba = crate::captura::muestra(&lineal, 0.5, 0.25);
    assert_eq!(fila_arriba, [100.0, 0.0, 100.0, 255.0]);

    // En el centro del texel (0,0) y en la esquina (0,0) con ClampToEdge no hay mezcla.
    assert_eq!(
        crate::captura::muestra(&lineal, 0.25, 0.25),
        [200.0, 0.0, 0.0, 255.0]
    );
    assert_eq!(
        crate::captura::muestra(&lineal, 0.0, 0.0),
        [200.0, 0.0, 0.0, 255.0]
    );

    // Con filtrado Nearest se devuelve el texel más cercano sin interpolar.
    let mut cercano = crate::texturas::Imagen::lisa_con_opciones(
        2,
        2,
        egui::Color32::TRANSPARENT,
        egui::TextureOptions::NEAREST,
    );
    cercano.poner(0, 0, egui::Color32::from_rgba_premultiplied(200, 0, 0, 255));
    cercano.poner(1, 0, egui::Color32::from_rgba_premultiplied(0, 0, 200, 255));
    assert_eq!(
        crate::captura::muestra(&cercano, 0.49, 0.25),
        [200.0, 0.0, 0.0, 255.0]
    );
    assert_eq!(
        crate::captura::muestra(&cercano, 0.51, 0.25),
        [0.0, 0.0, 200.0, 255.0]
    );
}

/// La captura pedida por el protocolo llega como PNG en Base64.
#[test]
fn la_captura_por_el_protocolo_es_un_png() {
    let mut sesion = sesion_de_prueba();
    let respuesta = pedir(&mut sesion, json!({"accion":"captura"}));
    let base64 = respuesta["resultado"]["png_base64"].as_str().expect("png");
    // «iVBORw0KGgo» es la firma de PNG en Base64.
    assert!(
        base64.starts_with("iVBORw0KGgo"),
        "{}",
        &base64[..20.min(base64.len())]
    );
    assert_eq!(respuesta["resultado"]["ancho"], PANTALLA.x as u32);
    let sin_carpeta = sesion.atender(&json!({"accion":"captura","archivo":"a.png"}).to_string());
    assert_eq!(codigo(&sin_carpeta), "ruta_no_permitida");
}

/// Las sumas y la codificación coinciden con los valores de referencia de sus normas.
#[test]
fn el_png_usa_sumas_y_base64_correctos() {
    assert_eq!(png::crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(png::adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(png::base64(b"Man"), "TWFu");
    assert_eq!(png::base64(b"Ma"), "TWE=");
    assert_eq!(png::base64(b"M"), "TQ==");
    assert_eq!(png::base64(b""), "");

    let datos: Vec<u8> = (0..70_000_u32).map(|i| (i % 251) as u8).collect();
    let flujo = png::zlib_almacenado(&datos);
    // Cabecera, dos bloques de cinco bytes de cabecera más sus datos, y la suma final.
    assert_eq!(flujo.len(), 2 + 5 + 65_535 + 5 + (70_000 - 65_535) + 4);
    assert_eq!(flujo[2], 0, "el primer bloque no es el último");
    assert_eq!(flujo[2 + 5 + 65_535], 1, "el segundo bloque es el último");

    let archivo = png::codificar_png(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]);
    assert_eq!(
        &archivo[..8],
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
    );
    // El trozo IEND vacío lleva siempre la misma CRC.
    assert_eq!(&archivo[archivo.len() - 4..], &[0xAE, 0x42, 0x60, 0x82]);
}

/// Una ruta que sale de la carpeta se rechaza por su forma, antes de tocar el disco.
#[test]
fn las_rutas_que_salen_de_la_carpeta_se_rechazan() {
    for mala in ["", "  ", "../fuera.txt", "a/../../b", "/raiz.txt", "."] {
        let fallo = rutas::forma_relativa_valida(mala).expect_err(mala);
        assert_eq!(fallo.codigo(), CodigoDeFallo::RutaNoPermitida, "{mala}");
    }
    assert_eq!(
        rutas::forma_relativa_valida("./sub/nota.txt").expect("válida"),
        std::path::Path::new("sub").join("nota.txt")
    );
}

/// Una carpeta autorizada (`dentro`) junto a otra que no lo está (`fuera`), en una carpeta de
/// prueba que se borra al terminar.
#[cfg(unix)]
fn dentro_y_fuera() -> (CarpetaDePrueba, std::path::PathBuf, std::path::PathBuf) {
    let base = CarpetaDePrueba::nueva();
    let dentro = base.0.join("dentro");
    let fuera = base.0.join("fuera");
    std::fs::create_dir_all(&dentro).expect("carpeta de dentro");
    std::fs::create_dir_all(&fuera).expect("carpeta de fuera");
    (base, dentro, fuera)
}

/// Un enlace colgante dentro de la carpeta, que apunta a un archivo de fuera que aún no existe,
/// no saca la escritura: se rechaza y fuera no aparece nada.
#[cfg(unix)]
#[test]
fn escribir_en_un_enlace_colgante_se_rechaza_y_no_crea_nada_fuera() {
    let (_base, dentro, fuera) = dentro_y_fuera();
    let objetivo = fuera.join("escapado.png");
    std::os::unix::fs::symlink(&objetivo, dentro.join("captura.png")).expect("enlace colgante");
    let carpeta = rutas::CarpetaConfinada::nueva(&dentro).expect("carpeta autorizada");

    let fallo = carpeta
        .escribir("captura.png", b"PNG")
        .expect_err("el enlace colgante se acepta");

    assert_eq!(fallo.codigo(), CodigoDeFallo::RutaNoPermitida);
    assert!(!objetivo.exists(), "se creó un archivo fuera de la carpeta");
}

/// Un enlace a un archivo de fuera que ya existe se rechaza y ese archivo queda intacto.
#[cfg(unix)]
#[test]
fn escribir_en_un_enlace_a_un_archivo_de_fuera_se_rechaza_y_lo_deja_intacto() {
    let (_base, dentro, fuera) = dentro_y_fuera();
    let objetivo = fuera.join("existente.png");
    std::fs::write(&objetivo, b"original").expect("archivo de fuera");
    std::os::unix::fs::symlink(&objetivo, dentro.join("captura.png")).expect("enlace");
    let carpeta = rutas::CarpetaConfinada::nueva(&dentro).expect("carpeta autorizada");

    let fallo = carpeta
        .escribir("captura.png", b"PNG")
        .expect_err("el enlace a un archivo de fuera se acepta");

    assert_eq!(fallo.codigo(), CodigoDeFallo::RutaNoPermitida);
    assert_eq!(std::fs::read(&objetivo).expect("leer"), b"original");
}

/// Aunque un enlace aparezca después de comprobar la ruta, colocar los bytes no lo sigue: la
/// entrada pasa a ser un archivo normal dentro de la carpeta y lo de fuera no cambia.
#[cfg(unix)]
#[test]
fn colocar_los_bytes_sustituye_el_enlace_sin_seguirlo() {
    let (_base, dentro, fuera) = dentro_y_fuera();
    let existente = fuera.join("existente.png");
    std::fs::write(&existente, b"original").expect("archivo de fuera");
    let colgante = fuera.join("escapado.png");
    for (nombre, objetivo) in [("a.png", &existente), ("b.png", &colgante)] {
        let enlace = dentro.join(nombre);
        std::os::unix::fs::symlink(objetivo, &enlace).expect("enlace");

        rutas::colocar_los_bytes(&enlace, b"PNG").expect("colocar los bytes");

        let datos = std::fs::symlink_metadata(&enlace).expect("la entrada existe");
        assert!(
            datos.file_type().is_file(),
            "{nombre} sigue siendo un enlace"
        );
        assert_eq!(std::fs::read(&enlace).expect("leer"), b"PNG");
    }
    assert_eq!(std::fs::read(&existente).expect("leer"), b"original");
    assert!(!colgante.exists(), "se creó un archivo fuera de la carpeta");
}

/// Cuántos números de temporal, a partir del próximo, cubre la prueba de los temporales
/// ocupados. El contador es de todo el proceso: mientras la prueba planta sus enlaces, las otras
/// pruebas en paralelo pueden avanzarlo, y entre todas escriben muy por debajo de esta cifra.
#[cfg(unix)]
const TEMPORALES_CUBIERTOS: u64 = 4096;

/// Alguien que puede crear entradas en la carpeta deja enlaces hacia fuera con los nombres que
/// tomaría el temporal, desde el próximo número. La escritura no sigue ninguno: sale bien
/// dentro y fuera no se crea nada.
#[cfg(unix)]
#[test]
fn un_enlace_con_el_nombre_del_temporal_no_saca_la_escritura() {
    let (_base, dentro, fuera) = dentro_y_fuera();
    let destino = dentro.join("captura.png");
    let primero = rutas::proximo_temporal();
    for numero in primero..primero + TEMPORALES_CUBIERTOS {
        let temporal = rutas::nombre_del_temporal(&destino, std::process::id(), numero);
        let objetivo = fuera.join(format!("escapado-{numero}"));
        std::os::unix::fs::symlink(&objetivo, &temporal).expect("enlace con nombre de temporal");
    }
    let carpeta = rutas::CarpetaConfinada::nueva(&dentro).expect("carpeta autorizada");

    let escrito = carpeta.escribir("captura.png", b"PNG").expect("escribir");

    let datos = std::fs::symlink_metadata(&escrito).expect("el destino existe");
    assert!(datos.file_type().is_file(), "el destino no es un archivo");
    assert_eq!(std::fs::read(&escrito).expect("leer"), b"PNG");
    let creados = std::fs::read_dir(&fuera).expect("listar fuera").count();
    assert_eq!(creados, 0, "se crearon archivos fuera de la carpeta");
}

/// Una subcarpeta que es un enlace a una carpeta de fuera no saca la escritura: se rechaza y
/// fuera no aparece nada.
#[cfg(unix)]
#[test]
fn escribir_en_una_subcarpeta_enlazada_hacia_fuera_se_rechaza() {
    let (_base, dentro, fuera) = dentro_y_fuera();
    std::os::unix::fs::symlink(&fuera, dentro.join("sub")).expect("subcarpeta enlazada");
    let carpeta = rutas::CarpetaConfinada::nueva(&dentro).expect("carpeta autorizada");

    let fallo = carpeta
        .escribir("sub/captura.png", b"PNG")
        .expect_err("la subcarpeta enlazada hacia fuera se acepta");

    assert_eq!(fallo.codigo(), CodigoDeFallo::RutaNoPermitida);
    let creados = std::fs::read_dir(&fuera).expect("listar fuera").count();
    assert_eq!(creados, 0, "se creó un archivo fuera de la carpeta");
}

/// Un archivo normal dentro de la carpeta se escribe, también encima de otro, y no deja
/// temporales al lado.
#[test]
fn escribir_un_archivo_normal_dentro_de_la_carpeta() {
    let base = CarpetaDePrueba::nueva();
    let carpeta = rutas::CarpetaConfinada::nueva(&base.0).expect("carpeta autorizada");
    for bytes in [&b"uno"[..], &b"dos"[..]] {
        let escrito = carpeta.escribir("captura.png", bytes).expect("escribir");
        assert_eq!(std::fs::read(&escrito).expect("leer"), bytes);
    }
    let entradas = std::fs::read_dir(&base.0).expect("listar").count();
    assert_eq!(entradas, 1, "quedaron temporales junto al archivo");
}

/// Una acción propia llega a la aplicación y la sesión espera a sus trabajos; una desconocida
/// se rechaza con su código.
#[test]
fn las_acciones_propias_llegan_a_la_aplicacion() {
    let mut sesion = sesion_de_prueba();
    let respuesta = pedir(&mut sesion, json!({"accion":"trabajar","referencia":"r1"}));
    assert_eq!(respuesta["referencia"], "r1");
    assert_eq!(respuesta["resultado"]["empezado"], true);
    assert_eq!(respuesta["estado"]["trabajos_pendientes"], false);
    let rechazada = sesion.atender(&json!({"accion":"rechazar"}).to_string());
    assert_eq!(codigo(&rechazada), "accion_rechazada");
    let desconocida = sesion.atender(&json!({"accion":"volar"}).to_string());
    assert_eq!(codigo(&desconocida), "accion_desconocida");
}

/// El bucle responde una línea por petición, sobrevive a lo mal formado y para al pedir salir.
#[test]
fn el_bucle_responde_por_lineas_y_para_al_salir() {
    let mut sesion = sesion_de_prueba();
    let entrada =
        "no es json\n\n{\"accion\":\"estado\"}\n{\"accion\":\"salir\"}\n{\"accion\":\"estado\"}\n";
    let mut salida = Vec::new();
    bucle::atender(entrada.as_bytes(), &mut salida, &mut sesion).expect("bucle");
    let texto = String::from_utf8(salida).expect("salida UTF-8");
    let respuestas: Vec<Value> = texto
        .lines()
        .map(|linea| serde_json::from_str(linea).expect("respuesta JSON"))
        .collect();
    assert_eq!(respuestas.len(), 3, "{texto}");
    assert_eq!(codigo(&respuestas[0]), "peticion_mal_formada");
    assert_eq!(respuestas[1]["ok"], true);
    assert_eq!(respuestas[2]["ok"], true);
    assert!(sesion.terminada());
}

/// Tope de espera corto de la aplicación que nunca termina sus trabajos.
const TOPE_CORTO: std::time::Duration = std::time::Duration::from_millis(200);

/// Lo más que puede tardar la respuesta con ese tope: holgado para una máquina lenta y muy por
/// debajo del tope por omisión, así que solo se cumple si la sesión usa el de la aplicación.
const LIMITE_CON_TOPE_CORTO: std::time::Duration = std::time::Duration::from_secs(2);

/// Aplicación cuyos trabajos de fondo nunca terminan, con un tope de espera propio.
struct AppQueNoTermina;

impl AplicacionInspeccionable for AppQueNoTermina {
    fn fotograma(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add(egui::Label::new("Trabajando"));
        });
    }

    fn estado_propio(&self, _ultimo: &UltimoFotograma) -> Value {
        json!({})
    }

    fn accion_propia(&mut self, nombre: &str, _datos: &Value) -> Option<Result<Value, Fallo>> {
        (nombre == "trabajar").then(|| Ok(json!({ "empezado": true })))
    }

    fn trabajos_pendientes(&self) -> bool {
        true
    }

    fn tiempo_maximo_hasta_el_reposo(&self) -> std::time::Duration {
        TOPE_CORTO
    }
}

/// La espera hasta el reposo la fija la aplicación: con trabajos que nunca terminan y un tope
/// corto, la respuesta es tiempo_agotado en cuanto pasa ese tope, no el de por omisión.
#[test]
fn la_espera_hasta_el_reposo_la_fija_la_aplicacion() {
    assert!(TOPE_CORTO < LIMITE_CON_TOPE_CORTO);
    assert!(LIMITE_CON_TOPE_CORTO < crate::TIEMPO_MAXIMO_HASTA_EL_REPOSO_POR_DEFECTO);
    let mut sesion = Sesion::nueva(egui::Context::default(), AppQueNoTermina, PANTALLA, None);
    let inicio = std::time::Instant::now();
    let respuesta = sesion.atender(&json!({"accion":"trabajar"}).to_string());
    let tardado = inicio.elapsed();
    assert_eq!(codigo(&respuesta), "tiempo_agotado", "{respuesta}");
    assert!(
        tardado < LIMITE_CON_TOPE_CORTO,
        "tardó {tardado:?}: no usó el tope de la aplicación"
    );
}

/// Sin tope propio, una aplicación espera el de por omisión.
#[test]
fn sin_tope_propio_se_espera_el_de_por_omision() {
    assert_eq!(
        AppDePrueba::default().tiempo_maximo_hasta_el_reposo(),
        crate::TIEMPO_MAXIMO_HASTA_EL_REPOSO_POR_DEFECTO
    );
}

/// Archivos y carpetas de la biblioteca que viajan con ella y se revisan en la prueba de datos
/// privados. El `.gitignore` queda fuera porque no viaja con las copias y excluye el material de
/// trabajo local del repositorio original.
const LO_QUE_SE_VERSIONA: [&str; 9] = [
    "Cargo.toml",
    "Cargo.lock",
    "README.md",
    "mejoras.md",
    "LICENSE",
    "src",
    "examples",
    "tests",
    "documentacion",
];

/// Único dominio de correo admitido: el que asigna GitHub para no publicar el correo real.
const DOMINIO_DE_CORREO_ADMITIDO: &str = "users.noreply.github.com";

/// Lista privada de fragmentos prohibidos, en la carpeta que contiene la biblioteca. Solo existe
/// junto al original: en las copias de los programas no está, y la prueba se queda con las formas
/// genéricas. Nunca se copia dentro de la biblioteca.
const LISTA_PRIVADA: &str = "fragmentos-privados.txt";

/// Todos los archivos de una carpeta, recorrida entera.
fn archivos_de(carpeta: &Path, encontrados: &mut Vec<PathBuf>) {
    let Ok(entradas) = std::fs::read_dir(carpeta) else {
        return;
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if ruta.is_dir() {
            archivos_de(&ruta, encontrados);
        } else {
            encontrados.push(ruta);
        }
    }
}

/// Si el texto contiene una ruta con letra de unidad: una letra suelta, dos puntos y una barra.
/// La letra no puede ir pegada a otra, para no confundirla con el esquema de una dirección web.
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

/// Si el texto contiene una carpeta personal o una dirección IP de una red privada. Las formas se
/// componen aquí para que este archivo no las contenga tal cual.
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

/// Si el fragmento aparece como tal: cuando empieza o termina en letra o cifra, no puede ir pegado
/// a otra, para que un fragmento no salte dentro de una palabra legítima más larga.
fn contiene_fragmento(texto: &str, fragmento: &str) -> bool {
    let pegado = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    texto.match_indices(fragmento).any(|(posicion, _)| {
        let antes = texto[..posicion].chars().next_back();
        let despues = texto[posicion + fragmento.len()..].chars().next();
        let primera = fragmento.chars().next();
        let ultima = fragmento.chars().next_back();
        !(pegado(primera) && pegado(antes)) && !(pegado(ultima) && pegado(despues))
    })
}

/// La biblioteca viaja con la copia a cada programa y puede publicarse con él: ningún archivo que
/// se versiona contiene rutas del equipo, carpetas personales, direcciones de redes privadas,
/// correos distintos del que asigna GitHub ni los fragmentos de la lista privada, si existe.
#[test]
fn la_biblioteca_no_contiene_datos_privados() {
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !raiz.join(LISTA_PRIVADA).exists(),
        "la lista privada no puede ir dentro de la biblioteca"
    );
    let privados: Vec<String> = raiz
        .parent()
        .and_then(|carpeta| std::fs::read_to_string(carpeta.join(LISTA_PRIVADA)).ok())
        .unwrap_or_default()
        .lines()
        .map(|linea| linea.trim().to_lowercase())
        .filter(|linea| !linea.is_empty() && !linea.starts_with('#'))
        .collect();
    let mut archivos = Vec::new();
    for nombre in LO_QUE_SE_VERSIONA {
        let ruta = raiz.join(nombre);
        if ruta.is_dir() {
            archivos_de(&ruta, &mut archivos);
        } else if ruta.is_file() {
            archivos.push(ruta);
        }
    }
    archivos.sort();
    assert!(archivos.len() >= 10, "faltan archivos: {archivos:?}");
    let mut quejas = Vec::new();
    for archivo in archivos {
        let Ok(texto) = std::fs::read_to_string(&archivo) else {
            continue;
        };
        for (indice, linea) in texto.lines().enumerate() {
            let minusculas = linea.to_lowercase();
            let mut motivos = Vec::new();
            if tiene_letra_de_unidad(&minusculas) {
                motivos.push("una ruta con letra de unidad".to_string());
            }
            if tiene_ruta_personal_o_red_privada(&minusculas) {
                motivos.push("una carpeta personal o una red privada".to_string());
            }
            for correo in correos_no_admitidos(&minusculas) {
                motivos.push(format!("el correo {correo}"));
            }
            for fragmento in privados
                .iter()
                .filter(|f| contiene_fragmento(&minusculas, f))
            {
                motivos.push(format!("un fragmento de la lista privada («{fragmento}»)"));
            }
            for motivo in motivos {
                quejas.push(format!("{}:{}: {motivo}", archivo.display(), indice + 1));
            }
        }
    }
    assert!(
        quejas.is_empty(),
        "la biblioteca no puede contener datos privados:\n  - {}",
        quejas.join("\n  - ")
    );
}

/// Las formas genéricas saltan con lo que tienen que saltar y no con lo legítimo.
#[test]
fn las_formas_genericas_de_datos_privados_distinguen_lo_legitimo() {
    let unidad = format!("{}:{}carpeta", 'm', '\\');
    assert!(tiene_letra_de_unidad(&format!("está en {unidad}")));
    assert!(!tiene_letra_de_unidad("https://docs.rs/egui/latest/egui/"));
    assert!(tiene_ruta_personal_o_red_privada(&format!(
        "{0}home{0}x",
        '/'
    )));
    assert!(!tiene_ruta_personal_o_red_privada(
        "~/.config/aplicacion/ajustes.json"
    ));
    let ajeno = format!("alguien{}ejemplo.com", '@');
    assert_eq!(correos_no_admitidos(&ajeno), vec![ajeno]);
    let admitido = format!("celtidcs{}{DOMINIO_DE_CORREO_ADMITIDO}", '@');
    assert!(correos_no_admitidos(&admitido).is_empty());
    assert!(contiene_fragmento("lo dijo el vecino.", "el vecino"));
    assert!(!contiene_fragmento("los vecinos", "vecino"));
}
