copus_decoder

Decodificador de audio Opus (RFC 6716 con las correcciones de RFC 8251) escrito en Rust puro con forbid(unsafe_code), sin FFI ni dependencias de C. Recibe paquetes Opus individuales o paquetes multiflujo en el formato del anexo B de RFC 6716 y devuelve audio PCM en enteros de 16 bits o en coma flotante de 32 bits normalizada.

Qué hace

El crate ofrece dos decodificadores: OpusDecoder para flujos mono o estéreo y OpusMultistreamDecoder para flujos multicanal (como 5.1, 7.1 o varios flujos independientes). Ambos admiten los tres modos de Opus (CELT, SILK e híbrido) y las transiciones entre ellos, con salida a 8, 12, 16, 24 o 48 kHz.

Oculta paquetes perdidos pasando una porción vacía, trata la transmisión discontinua (DTX) y recupera pérdidas mediante corrección de errores en banda (FEC) cuando el paquete siguiente trae datos LBRR, comprobables de antemano con packet_has_lbrr. El camino interno trabaja íntegramente en coma flotante de 32 bits: decode_float devuelve la señal normalizada sin recorte suave, mientras que decode aplica el recorte suave de libopus (también disponible como pcm_soft_clip) y convierte a 16 bits una sola vez al final.

No codifica, no lee contenedores como Ogg o WebM y no utiliza instrucciones SIMD. Su única dependencia externa es thiserror. En los doce vectores oficiales de conformidad de RFC 8251 a 48 kHz en estéreo, la salida difiere como mucho en una unidad de 16 bits (cuatro en el vector 08), y en coma flotante los vectores 01, 10 y 11 quedan a menos de 10^-7 de opus_decode_float de libopus 1.6.1.

Cómo se usa

Un programa la declara como dependencia por ruta, con una copia íntegra de una versión etiquetada en la carpeta bibliotecas/copus_decoder del propio programa. La línea del Cargo.toml del programa es copus_decoder = { path = "bibliotecas/copus_decoder" }.

El recorrido mínimo es crear un OpusDecoder con OpusDecoder::new(frecuencia, canales), reservar un búfer de salida de longitud decodificador.max_frame_size_per_channel() * canales y pasar cada paquete a decode o decode_float. Un paquete vacío activa la ocultación de pérdida; si se detecta pérdida y el paquete siguiente tiene packet_has_lbrr(&paquete) igual a true, se llama primero con fec igual a true y después con fec igual a false. Tras un salto en el flujo se llama a reset. Para flujos multicanal se usa OpusMultistreamDecoder::new con la tabla de mapeo de canales y su método max_frame_size_per_channel.

El ejemplo integracion_de_referencia de la carpeta examples es la integración de referencia: muestra en código la forma única de conectar la biblioteca, y los programas que la usan copian de él su módulo decodificacion_opus. Cargo lo compila y cargo test ejecuta sus pruebas, así que no puede quedarse atrás respecto de la biblioteca. Con cargo run --example integracion_de_referencia muestra por pantalla un recorrido completo de decodificación mono, estéreo, coma flotante, ocultación y multiflujo.

Cómo se compila y se prueba

Se ha probado con Rust 1.85 o superior en Linux y en Windows, ambos sobre x86-64. Las órdenes, desde la raíz del repositorio, son estas:

cargo build
cargo test --all-features
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
cargo doc --all-features --no-deps
cargo audit

Las pruebas por defecto no necesitan red ni archivos fuera del repositorio. Las pruebas de conformidad completa con RFC 8251 y de comparación extensa con libopus están marcadas como ignoradas y leen los vectores desde las variables de entorno OPUS_TESTVECTORS_DIR y OPUS_REFERENCIA_LIBOPUS_DIR.

Licencia

GNU General Public License versión 3 o posterior (GPL-3.0-or-later), cuyo texto íntegro está en el archivo LICENSE. Deriva de opus-decoder 0.1.1 (Tadeusz Wójcik, bajo la rama Apache-2.0, compatible con GPLv3) y del algoritmo de referencia libopus (Xiph.Org, BSD-3-Clause). Los textos de licencia originales están en la carpeta licencias y los cambios sobre el original se resumen en AVISO.md.

Historial de cambios

Versión 0.3.0, del 10 de diciembre de 2026. Lleva el camino interno de CELT, transiciones, fundidos y suma híbrida a coma flotante real de 32 bits, añade el recorte suave de libopus (opus_pcm_soft_clip) en decode y como función pública pcm_soft_clip, corrige las transiciones cortas de SILK tras pérdida (varios_f0_p9 baja de 24 a 1) y el multiflujo con FEC en banda (diferencia 0 exacta frente a libopus), añade Debug a ambos decodificadores, Clone, Copy, PartialEq y Eq a OpusError y el método OpusMultistreamDecoder::max_frame_size_per_channel, e incorpora la integración de referencia y la prueba de datos privados.

Versión 0.2.1, del 30 de octubre de 2026. Permisos explícitos de creación de archivos en los programas auxiliares de referencia.

Versión 0.2.0, del 30 de octubre de 2026. Alineación extensa con libopus 1.6.1: ocultación SILK y CELT, DTX, FEC en banda, multiflujo autodelimitado, remuestreo a todas las frecuencias y pruebas de fuzzing.

Versión 0.1.1, del 27 de octubre de 2026. Correcciones de conformidad RFC 8251 y comprobación estricta de final_range.

Versión 0.1.0, del 26 de octubre de 2026. Retirada de registros de depuración del paquete original y auditoría inicial de código.
