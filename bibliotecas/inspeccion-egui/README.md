inspeccion-egui

Biblioteca en Rust para inspeccionar cualquier aplicación hecha con egui sin ventana ni tarjeta gráfica. La aplicación arranca entera, con su interfaz real, pero en lugar de leer el ratón y el teclado recibe peticiones en JSON, una por línea, y responde con lo que vería una persona. Está pensada para que un programa de pruebas, o un agente que no puede mirar la pantalla, pulse botones, abra menús, escriba, arrastre, espere y compruebe el resultado tal como lo haría alguien sentado delante.

Qué hace

La sesión (Sesion) lleva un contexto de egui propio, la aplicación, un reloj simulado y una pantalla del tamaño que se pida. Atiende cada petición: la convierte en la secuencia de fotogramas que reproduce el gesto, los ejecuta y compone la respuesta con el estado resultante.

El bucle (bucle::atender) es la única parte que lee y escribe el protocolo: una petición por línea en la entrada y una respuesta por línea en la salida, hasta que la entrada se cierra o se pide salir. Es genérico sobre los flujos, así que se prueba en memoria igual que se usa con la entrada y la salida estándar.

El rasgo AplicacionInspeccionable es lo que implementa la aplicación: dibujar su fotograma, añadir al estado lo que solo ella sabe, atender las acciones que la biblioteca no conoce, decir si tiene trabajos de fondo pendientes y, si quiere, fijar su título de ventana y cuánto se espera a esos trabajos.

La descripción de la pantalla sale del árbol de accesibilidad de egui (el mismo que leería un lector de pantalla), de los textos pintados con su posición y su opacidad (pintado::textos_pintados, útil para lo que no tiene nodo) y de los textos emergentes visibles.

La captura pinta la pantalla del último fotograma por software, con un rasterizador y un codificador PNG propios, sin tarjeta gráfica.

La carpeta confinada (CarpetaConfinada) es el único sitio donde la inspección lee y escribe archivos: rechaza las rutas que salen de ella y los destinos que son enlaces simbólicos.

Los fallos (Fallo, con su CodigoDeFallo) llevan un código estable y un detalle técnico.

Las pruebas no necesitan ventana, tarjeta gráfica ni red: cada una monta una aplicación mínima dentro de una sesión y usa carpetas temporales propias que se borran al terminar.

Cómo se usa

La biblioteca se declara por ruta en el Cargo.toml del programa:

inspeccion-egui = { path = "bibliotecas/inspeccion-egui" }

El programa envuelve su aplicación en un adaptador que implementa AplicacionInspeccionable. Cuando le piden la inspección por la línea de órdenes, crea una CarpetaConfinada con la carpeta que le dan, monta una Sesion con un contexto de egui nuevo, el adaptador, el tamaño de su ventana y esa carpeta, y llama a bucle::atender con la entrada y la salida estándar. El fotograma del adaptador debe ser exactamente el de la aplicación de escritorio, la misma función que llama la ventana normal: así lo que se inspecciona es la interfaz de verdad y no una imitación.

El ejemplo integracion_de_referencia de la carpeta examples es la integración de referencia: muestra en código la forma única de conectar la biblioteca, y los programas que la usan copian de él su módulo inspeccion. Cargo lo compila y cargo test ejecuta sus pruebas, así que no puede quedarse atrás respecto de la biblioteca.

El protocolo

Cada petición es un objeto JSON en una sola línea, con el campo accion. Cada petición recibe exactamente una línea de respuesta. Las líneas en blanco se ignoran. Una línea que no se entiende recibe una respuesta de fallo y la sesión sigue: nunca cae por una petición mal formada. Cualquier petición puede llevar un campo referencia, de cualquier tipo, que la respuesta repite tal cual para emparejarlas.

Quien maneja el proceso tiene que leer cada respuesta antes de mandar la siguiente petición o de dejar de leer. Una respuesta trae el estado entero de la pantalla y puede ocupar decenas de kilobytes; si nadie la lee, llena la tubería de la salida (en Windows caben unos pocos kilobytes) y el proceso se queda bloqueado escribiéndola. La respuesta a salir es corta a propósito, para que el proceso termine aunque nadie la lea.

Una respuesta correcta tiene esta forma:

{"ok":true,"referencia":7,"resultado":{...},"estado":{...}}

y una de fallo, esta:

{"ok":false,"referencia":7,"error":{"codigo":"elemento_no_encontrado","detalle":"..."},"estado":{...}}

El código de fallo es estable y es lo que debe mirar un programa; el detalle es una explicación técnica para quien lea el registro. Los códigos son peticion_mal_formada, accion_desconocida, destino_no_valido, elemento_no_encontrado, tecla_desconocida, modificador_desconocido, valor_fuera_de_rango, ruta_no_permitida, ruta_inexistente, escritura_fallida, argumentos_no_validos, tiempo_agotado, accion_rechazada, elemento_fuera_de_la_vista y ventana_no_encontrada. Una petición que no es JSON o no tiene accion no lleva estado en la respuesta, porque no llegó a ejecutarse nada.

El estado

Todas las respuestas, salvo las de petición mal formada y la de salir, traen el estado de la pantalla después de ejecutar la petición. Sus campos son:

fotograma y tiempo: cuántos fotogramas se han ejecutado y cuántos segundos marca el reloj simulado.

pantalla: el tamaño de la pantalla simulada, en puntos. Todas las coordenadas del protocolo van en puntos, con el origen arriba a la izquierda.

puntero: la última posición del puntero, o nulo si no se ha movido nunca.

titulo_de_la_ventana: el título que tendría la ventana, el último que la aplicación ordenó a egui o, si no ordenó ninguno, el que da la aplicación.

accesibilidad: el campo foco, con el identificador del control que tiene el teclado, y nodos, la lista de controles en orden de lectura. Cada nodo lleva id, padre, rol (Button, CheckBox, TextInput y los demás nombres de AccessKit), etiqueta, valor, rect, desactivado, marcado (verdadero, falso o mixto en las casillas), expandido y seleccionado. Un rect tiene las esquinas x0, y0, x1, y1 y su centro.

textos: cada texto pintado en la pantalla, con su rect y su opacidad, de 0 a 1. Aquí aparecen también los textos que se pintan a mano y no tienen nodo de accesibilidad.

emergentes: los textos de los textos emergentes que se ven en ese momento.

trabajos_pendientes: si la aplicación dice tener todavía trabajos de fondo.

aplicacion: lo que añade la aplicación, con la forma que ella decida.

ventanas: lista de ventanas secundarias (viewports de egui, inmediatos o diferidos) abiertas en el último fotograma. Cada entrada lleva id (identificador hexadecimal estable), padre ("principal" o el id de su ventana padre), clase ("inmediata" o "diferida"), titulo, pantalla, puntero, accesibilidad, textos y emergentes. Sin ventanas secundarias abiertas, la lista está vacía.

Varias ventanas

Cualquier petición que actúa sobre una pantalla (clic, doble_clic, clic_derecho, clic_central, mover_puntero, pasar_por_encima, arrastrar, tecla, escribir, rueda, tamano_pantalla, captura, cerrar_ventana o estado) acepta un campo opcional ventana. Si se omite o vale "principal", actúa sobre la ventana principal. Si lleva el id o el título exacto de una ventana secundaria abierta, busca los destinos, envía los eventos, redimensiona o captura en esa ventana. Si ninguna ventana abierta coincide, la respuesta es ventana_no_encontrada.

Dónde actuar

Las peticiones de puntero indican el destino de una de estas formas, y solo de una:

x e y: un punto de la pantalla.

id: el centro del nodo de accesibilidad con ese identificador.

etiqueta: el centro del primer nodo, en orden de lectura, cuya etiqueta es exactamente esa.

etiqueta_contiene: lo mismo, con la primera etiqueta que contiene el texto.

texto: el centro del primer texto pintado que contiene el texto, útil para lo que no tiene nodo.

Si no se da ninguna forma, o se dan varias, la respuesta es destino_no_valido. Si el elemento no está en el último fotograma, elemento_no_encontrado.

Con id, etiqueta y etiqueta_contiene, el destino es el centro de la parte del control que se ve, porque un panel con desplazamiento puede dejar fuera de la vista una parte del control o el control entero. Si no se ve nada de él, la sesión le pide a ese panel que lo desplace hasta la vista, como haría un lector de pantalla, y el destino es donde ha quedado. Si ni así se ve, la respuesta es elemento_fuera_de_la_vista y el puntero no se mueve ni pulsa nada.

Las peticiones

estado devuelve solo el estado, sin hacer nada.

{"accion":"estado"}

clic, doble_clic, clic_derecho y clic_central llevan el puntero al destino, pulsan y sueltan. Un clic real dura varios fotogramas, como el de una persona: el puntero llega, se detiene un fotograma, se pulsa, se suelta y se deja un fotograma más para que la respuesta muestre ya el efecto. El resultado dice el punto pulsado.

{"accion":"clic","etiqueta":"Guardar"}

{"ok":true,"referencia":null,"resultado":{"punto":{"x":118.5,"y":11.0}},"estado":{...}}

mover_puntero lleva el puntero al destino sin pulsar.

{"accion":"mover_puntero","x":400,"y":300}

pasar_por_encima lleva el puntero al destino y lo deja quieto el tiempo que diga segundos (un segundo si no se dice), lo bastante para que aparezca el texto emergente, que se ve después en emergentes.

{"accion":"pasar_por_encima","etiqueta":"Guardar","segundos":1.0}

arrastrar pulsa en desde, mueve el puntero en pasos tramos iguales (diez si no se dice, como mucho seiscientos) y suelta en hasta. desde y hasta son objetos con cualquiera de las formas de destino. boton puede ser primario, secundario o central.

{"accion":"arrastrar","desde":{"x":600,"y":400},"hasta":{"x":700,"y":450},"pasos":10}

tecla pulsa y suelta una tecla, con el nombre que le da egui (Tab, Enter, Escape, ArrowDown, A, F2 y los demás) y una lista opcional de modificadores: ctrl, shift y alt. ctrl y comando son lo mismo en Windows y en Linux.

{"accion":"tecla","tecla":"S","modificadores":["ctrl"]}

escribir entrega un texto al control que tenga el foco, como lo entregaría el sistema tras el teclado.

{"accion":"escribir","texto":"Mi idea"}

rueda gira la rueda del ratón dx y dy puntos, con el puntero antes en el destino si se da.

{"accion":"rueda","x":640,"y":400,"dy":-120}

tamano_pantalla cambia el tamaño de la pantalla simulada, entre 100 y 3840 puntos por lado.

{"accion":"tamano_pantalla","ancho":1024,"alto":768}

avanzar ejecuta fotogramas sin entrada: los que diga fotogramas (uno si no se dice, como mucho 3600), o, con hasta_reposo en verdadero, los que hagan falta hasta que la aplicación no tenga trabajos de fondo. La espera tiene un tope en tiempo real, diez segundos salvo que la aplicación fije otro; pasado el tope, la respuesta es tiempo_agotado.

{"accion":"avanzar","hasta_reposo":true}

esperar deja pasar segundos del reloj simulado, fotograma a fotograma, como mucho sesenta. Sirve para los mensajes temporales, las animaciones y los textos emergentes.

{"accion":"esperar","segundos":2.5}

captura pinta la pantalla del último fotograma y la devuelve como PNG. Sin archivo, va en la respuesta codificada en Base64; con archivo, se escribe en esa ruta relativa a la carpeta y la respuesta dice cuántos bytes ocupa. Sin carpeta, pedir un archivo da ruta_no_permitida.

{"accion":"captura"}

{"ok":true,"referencia":null,"resultado":{"ancho":1280,"alto":800,"png_base64":"iVBORw0KGgo..."},"estado":{...}}

{"accion":"captura","archivo":"capturas/inicio.png"}

cerrar_ventana pide el cierre de la ventana elegida (o de la principal si no se indica ventana), igual que pulsar el botón de cierre del sistema.

{"accion":"cerrar_ventana","ventana":"Ajustes"}

salir responde y termina la sesión. Es la única respuesta que no trae el estado: así es corta, y el proceso termina aunque quien lo maneja no llegue a leerla.

{"accion":"salir"}

{"ok":true,"referencia":null,"resultado":null}

Cualquier otra acción se le pasa a la aplicación. Si la atiende, la sesión espera después a que no le queden trabajos de fondo, con el mismo tope que avanzar; si tampoco la conoce, la respuesta es accion_desconocida.

Las rutas de los archivos son siempre relativas a la carpeta. Se rechazan con ruta_no_permitida las absolutas, las que llevan unidad o suben con dos puntos, y las que, una vez resueltos los enlaces del disco, caen fuera de la carpeta. Al escribir se rechaza además un destino que sea un enlace simbólico, apunte adonde apunte.

Límites

Los diálogos nativos del sistema no se pueden mostrar sin ventana: la aplicación debe desactivarlos durante la inspección, o quedarían esperando a una persona que no está.

La captura no es la imagen exacta de la tarjeta gráfica. Se pinta por software a partir de lo que egui entrega para dibujar: usa filtrado bilineal cuando la textura pide filtrado lineal y el texel más cercano cuando pide Nearest, respetando el modo de borde de cada textura. Los bordes suavizados pueden diferir en una unidad de color por redondeo. Los colores del interior de las figuras y la disposición de la pantalla sí son los mismos. El fondo de partida es negro, como el del búfer que limpia una ventana real.

El reloj es simulado: cada fotograma avanza un sesentavo de segundo, sin esperar en tiempo real. Solo los trabajos de fondo de la aplicación se esperan en tiempo real. Un mensaje que la aplicación muestre durante un tiempo medido con el reloj real, y no con el de egui, se ve según ese reloj.

La salida a la red y a otros programas no se corta: lo que la aplicación haga al pulsar un botón, lo hace también durante la inspección.

Seguridad

La biblioteca no ejecuta nada por su cuenta ni abre conexiones: solo mueve el puntero y el teclado simulados sobre la aplicación y describe lo que se ve. Solo escribe archivos dentro de la carpeta confinada: comprueba cada ruta antes de usarla, rechaza las que salen de ella también a través de enlaces del disco y escribe con un archivo temporal nuevo que renombra encima del destino, sin seguir nunca un enlace. No usa código inseguro, y ninguna petición puede provocar un pánico: todo lo que sale mal es una respuesta de fallo con su código.

Cómo se compila y se prueba

Necesita Rust 1.95 o posterior. Se ha probado con Rust 1.100 en Windows y en Linux. Las órdenes son estas:

cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo doc --no-deps
cargo audit

Las pruebas no necesitan ventana, tarjeta gráfica ni red, y no tocan nada fuera de sus carpetas temporales.

Licencia

GPL-3.0 o posterior, como el programa en que nació. El texto íntegro está en LICENSE.

Historial de cambios

Versión 0.1.3, del 9 de diciembre de 2026. Compatible con la 0.1.2: no cambia ninguna firma de la API ni rompe peticiones anteriores. Añade soporte para varias ventanas (viewports inmediatos y diferidos de egui) con el campo ventanas en el estado, el selector opcional ventana en las peticiones, la acción cerrar_ventana y el código de fallo ventana_no_encontrada. La captura por software muestrea las texturas con filtrado bilineal cuando la textura es lineal y respeta el filtrado Nearest y el modo de borde. La prueba de datos privados deja fuera el .gitignore para que el repositorio original pueda excluir en él el material de trabajo local.

Versión 0.1.2, del 9 de diciembre de 2026. Compatible con la 0.1.1: no cambia ninguna función ni el protocolo. El Cargo.lock de la biblioteca fija serde, serde_core y serde_derive en la 1.0.230, porque la 1.0.229 de los tres paquetes se retiró de crates.io.

Versión 0.1.1, del 7 de diciembre de 2026. Compatible con la 0.1.0: no cambia ninguna función ni el protocolo. Los ejemplos con que se prueba la búsqueda de datos privados son ahora una dirección web y una ruta de configuración genéricas, que no citan ninguna herramienta concreta. El Cargo.lock de la biblioteca fija serde_json en la 1.0.157, que corrige los avisos de seguridad RUSTSEC-2026-0649 y RUSTSEC-2026-0650.

Versión 0.1.0, del 30 de noviembre de 2026. Primera versión, separada del programa en que nació. Sesión sin ventana sobre cualquier aplicación de egui, protocolo JSON por líneas, descripción de la pantalla por accesibilidad y textos pintados, destinos que un panel con desplazamiento deja fuera de la vista, capturas en PNG por software y carpeta confinada para los archivos. Cada aplicación puede fijar cuánto se espera a sus trabajos de fondo.
