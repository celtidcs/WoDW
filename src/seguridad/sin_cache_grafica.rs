//! Sin cachés de sombreadores del controlador gráfico.
//!
//! Al compilar los sombreadores de la interfaz, el controlador gráfico guarda
//! una copia en la carpeta del usuario, que sobrevive al cierre y delata que se
//! ha usado WoDW. Medido en Linux (2026-10-27): Mesa escribe en
//! `~/.cache/mesa_shader_cache` y el controlador de NVIDIA, en
//! `~/.cache/nvidia/GLCache`. Las dos cachés se desactivan con variables de
//! entorno que el controlador lee al crear el contexto OpenGL, así que se fijan
//! al arrancar, antes de abrir la ventana.
//!
//! En Windows no sirven (medido el 2026-10-27: el controlador de NVIDIA sigue
//! escribiendo en `%LOCALAPPDATA%\NVIDIA\GLCache` y Direct3D en
//! `%LOCALAPPDATA%\D3DSCache`) y no hay forma documentada de desactivarlas desde
//! un programa: queda declarado en `documentacion/defectos-conocidos.md`
//! (D-14). Se fijan igualmente, porque no estorban.
//!
//! Fuentes:
//! - Mesa: <https://docs.mesa3d.org/envvars.html> (`MESA_SHADER_CACHE_DISABLE`,
//!   «if set to `true`, disables the on-disk shader cache»).
//! - NVIDIA: <https://download.nvidia.com/XFree86/Linux-x86_64/580.95.05/README/openglenvvariables.html>
//!   (`__GL_SHADER_DISK_CACHE`, booleana: «Enables or disables the shader
//!   cache for direct rendering»).

/// Variables de entorno, con su valor, que desactivan las cachés de
/// sombreadores en disco. Se sobrescriben aunque el usuario las haya fijado:
/// la caché en disco es justo el rastro que se quiere evitar.
pub const VARIABLES_SIN_CACHE: &[(&str, &str)] = &[
    ("MESA_SHADER_CACHE_DISABLE", "true"),
    ("__GL_SHADER_DISK_CACHE", "0"),
];

/// Desactiva las cachés de sombreadores del controlador gráfico para este
/// proceso y los que lance.
///
/// Debe llamarse al principio de `main`, antes de crear hilos:
/// `std::env::set_var` no es seguro si otro hilo lee el entorno a la vez.
pub fn desactivar_caches_de_sombreadores() {
    for (variable, valor) in VARIABLES_SIN_CACHE {
        std::env::set_var(variable, valor);
    }
}
