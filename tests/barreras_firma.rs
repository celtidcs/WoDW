//! Barrera: la clave pública de firma que se publica, la de
//! `allowed_signers` (con la que se verifica) y la huella que cita la
//! documentación son la misma. Si alguien cambiara una sin las demás, los
//! usuarios no podrían comprobar las descargas, o comprobarían contra otra.

use sha2::{Digest, Sha256};

/// Huella SHA-256 (formato de `ssh-keygen -l`) del blob de una clave SSH en base64.
fn huella(blob_base64: &str) -> String {
    let blob = data_encoding::BASE64
        .decode(blob_base64.as_bytes())
        .expect("base64");
    format!(
        "SHA256:{}",
        data_encoding::BASE64_NOPAD.encode(&Sha256::digest(&blob))
    )
}

/// (tipo, blob) de una línea de clave pública.
fn clave(linea: &str) -> (String, String) {
    let mut partes = linea.split_whitespace();
    let tipo = partes.next().expect("tipo").to_string();
    (tipo, partes.next().expect("blob").to_string())
}

#[test]
fn la_clave_publicada_y_la_de_verificacion_coinciden_con_la_huella_documentada() {
    let publica = std::fs::read_to_string("firma/wodw-firma.pub").expect("wodw-firma.pub");
    let firmantes = std::fs::read_to_string("firma/allowed_signers").expect("allowed_signers");
    let (tipo, blob) = clave(&publica);
    assert_eq!(tipo, "ssh-ed25519");
    let linea = firmantes.lines().next().expect("una línea");
    assert!(
        linea.starts_with("publicaciones@wodw namespaces=\"file\" "),
        "{linea}"
    );
    let (tipo_f, blob_f) = clave(linea.splitn(3, ' ').nth(2).expect("clave"));
    assert_eq!(
        (tipo_f, blob_f),
        (tipo, blob.clone()),
        "allowed_signers no es la clave publicada"
    );
    let h = huella(&blob);
    for documento in ["firma/LEEME.md", "README.md"] {
        let texto = std::fs::read_to_string(documento).expect(documento);
        assert!(texto.contains(&h), "{documento} no cita la huella {h}");
    }
}

#[test]
fn la_huella_se_calcula_como_ssh_keygen() {
    // Calibración: huella que dio `ssh-keygen -l` para esta clave el 2026-10-31.
    assert_eq!(
        huella("AAAAC3NzaC1lZDI1NTE5AAAAIDuNudHLA0FaqoroZy93AtwgBQpvCFV/PhMxXeS9uqqW"),
        "SHA256:cgzB9ISXFk9ZzzM1pOJUOUs1db24Wjg8JpEklFgEiw0"
    );
}
