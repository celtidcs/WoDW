# Archivos de prueba de medios

Pequeños archivos generados con FFmpeg 8.1 para las barreras de `tests/`. No contienen nada más
que señales sintéticas (colores, tonos, la carta de ajuste `testsrc2`). Se regeneran así:

```sh
F="ffmpeg -hide_banner -loglevel error -y"
$F -f lavfi -i "color=c=red:s=8x8,format=yuv420p[a];color=c=blue:s=8x8,format=yuv420p[b];[a][b]hstack" -frames:v 1 -c:v libaom-av1 -still-picture 1 -pix_fmt yuv420p imagen.avif
for spec in "tono.mp3:libmp3lame" "tono.ogg:libvorbis" "tono.flac:flac" "tono.opus:libopus" "tono.m4a:aac"; do n=${spec%%:*}; c=${spec##*:}; ar=44100; [ "$c" = libopus ] && ar=48000; $F -f lavfi -i "sine=f=1000:d=1:sample_rate=$ar" -c:a $c -ar $ar -ac 1 $n; done
$F -f lavfi -i "aevalsrc=0.4*sin(2*PI*1000*t)+0.4*sin(2*PI*20000*t):s=44100:d=1" -c:a flac ultrasonido.flac
$F -f lavfi -i "testsrc2=s=64x48:r=10:d=1" -f lavfi -i "sine=f=440:d=1" -c:v libx264 -pix_fmt yuv420p -profile:v baseline -c:a aac -shortest video.mp4
$F -f lavfi -i "testsrc2=s=64x48:r=10:d=1" -f lavfi -i "sine=f=440:d=1" -c:v libaom-av1 -cpu-used 8 -pix_fmt yuv420p -c:a libopus -shortest video.webm
$F -f lavfi -i "testsrc2=s=64x48:r=10:d=1" -c:v libvpx-vp9 video-vp9.webm
$F -f lavfi -i "nullsrc=s=32x32:r=10:d=1,format=yuv420p,geq=lum='16+N*20':cb=128:cr=128" -c:v libx264 -profile:v high -bf 2 -x264-params b-adapt=0:scenecut=0 -g 10 -pix_fmt yuv420p orden-h264.mp4
$F -f lavfi -i "nullsrc=s=32x32:r=10:d=1,format=yuv420p,geq=lum='16+N*20':cb=128:cr=128" -c:v libaom-av1 -cpu-used 8 -pix_fmt yuv420p orden-av1.webm
```

`orden-*`: diez fotogramas grises, cada uno más claro que el anterior (luminancia 16 + 20·n), para
comprobar que los fotogramas salen en orden de presentación aunque el H.264 lleve fotogramas B.

## `tor-browser-16.0-navegacion.bin`

Bytes exactos de la petición que envió Tor Browser 16.0 para Windows al abrir
`http://127.0.0.1:18083/` escribiendo la dirección (nivel de seguridad «Estándar», con «Solicitar
versiones en inglés de las páginas web» activado). Descarga oficial
`tor-browser-windows-x86_64-portable-16.0.exe` de `dist.torproject.org` (SHA-256
`5bb6b180ff9f37535cc033821b3d94401e44df159dce9ffabaf3446b66ec940b`), con la firma comprobada contra
la clave de Tor Browser Developers (huella `EF6E286DDA85EA2A4BA7DE684E2C6E8793298290`). La única
preferencia cambiada fue `network.proxy.allow_hijacking_localhost = false`, que deja llegar a
`127.0.0.1` sin pasar por Tor y no altera las cabeceras. Capturada el 2026-10-31 con un servidor
local que guarda la petición tal cual. SHA-256:
`b525e174597dfb30059a7cb94bca78b57e2daf08dc5ee450a2ac0c9dfa359221`.

Frente a la captura de la 15.0.24 cambian solo el `User-Agent` (Firefox 140 → 153) y
`Accept-Language` (`en-US,en;q=0.5` → `en-US,en;q=0.9`). Si no se activa el inglés, Tor Browser
envía el idioma del sistema (por ejemplo `es-ES,es;q=0.9,en-US;q=0.8,en;q=0.7`), que distingue más.

No comprobado: si el nivel «Muy seguro» o la versión de Linux envían exactamente lo mismo.
