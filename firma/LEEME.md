# Firma de las publicaciones de WoDW

Cada publicación incluye `SHA256SUMS.txt`, con la huella de cada descarga, y `SHA256SUMS.txt.sig`,
su firma. La firma se hace con una clave ed25519 de SSH que solo tiene el responsable del proyecto,
protegida con contraseña. Comprobarla no necesita instalar nada: `ssh-keygen` viene con Windows 10
y 11 y con cualquier Linux.

- `wodw-firma.pub`: la clave pública. Su huella es
  `SHA256:cgzB9ISXFk9ZzzM1pOJUOUs1db24Wjg8JpEklFgEiw0`.
- `allowed_signers`: la misma clave en el formato que usa `ssh-keygen` para verificar.

Para comprobar una descarga, pon en la misma carpeta los archivos descargados, `SHA256SUMS.txt`,
`SHA256SUMS.txt.sig` y `allowed_signers`, y ejecuta:

```bash
ssh-keygen -Y verify -f allowed_signers -I publicaciones@wodw -n file -s SHA256SUMS.txt.sig < SHA256SUMS.txt
```

Si dice `Good "file" signature for publicaciones@wodw`, la lista de huellas es auténtica. Después
comprueba que tus archivos coinciden con ella: en Linux, `sha256sum -c SHA256SUMS.txt`; en Windows
(PowerShell), `Get-FileHash` sobre cada archivo y compara el resultado con la línea correspondiente.
