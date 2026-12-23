# Lista curada de anclas de confianza S/MIME

`catalog.json` es la lista de **anclas de confianza S/MIME** (raíces de CA con el
propósito de correo) que la ventana ofrece para confiar o desconfiar por cuenta.
Se **embebe en el binario** (`include_str!` en `src-tauri/src/anclas.rs`): va
versionada en el repo, sin lectura de disco ni red en tiempo de ejecución, y
atómica con la aplicación.

> **Importante:** esta lista **no otorga confianza por sí sola**. Hasta que la
> persona confía una ancla, su certificado no entra al almacén de la cuenta
> (`vasak-accounts`, tabla V22) y el motor de validación X.509 nunca dice
> «válido» (fail-safe). «Confiar» manda el DER a `AddSmimeTrustAnchor`;
> «desconfiar» lo saca con `RemoveSmimeTrustAnchor`.

## Formato

```json
{
  "version": "AAAA-MM-DD",          // fecha del volcado de CCADB
  "source": "…",                     // de qué informe de CCADB salió
  "anchors": [
    {
      "owner": "Actalis S.p.A.",                       // CCADB «CA Owner»
      "display_name": "Actalis Authentication Root CA", // CCADB «Certificate Name»
      "trust_bits": ["email"],                          // CCADB «Trust Bits»
      "not_after": "2030-09-22T11:22:02Z",              // CCADB «Valid To (GMT)», RFC 3339
      "certificate_pem": "-----BEGIN CERTIFICATE-----\n…\n-----END CERTIFICATE-----\n"
    }
  ]
}
```

- **`trust_bits` manda.** El cargador (`anclas::parse_catalog`) **descarta** toda
  entrada cuyos `trust_bits` no incluyan el propósito de correo (`email`, `S/MIME`
  o `smime`, sin distinguir mayúsculas). Es una guarda de seguridad: una raíz
  web-PKI/TLS **nunca** debe ofrecerse como ancla S/MIME (es el vector que cierra
  vasak-mail#100). No pongas raíces sin el bit de correo esperando que aparezcan.
- La **huella** no se declara: la deriva el cargador como `SHA-256(DER)` en
  hexadecimal minúscula, igual que el almacén, para que el estado de confianza
  empareje siempre. Igual conviene verificar cada PEM contra la huella publicada
  por CCADB al armar la lista (ver abajo).
- `certificate_pem` lleva **un** bloque `CERTIFICATE`. Un PEM ilegible o con el
  propósito de correo pero mal formado se reporta como «descartado»; la prueba
  `anclas` sobre el catálogo real exige que no haya ninguno.

## Cómo se regenera desde CCADB

1. Bajá el informe de CCADB de **CA Certificates** con el bit de confianza de
   **S/MIME (Email)** del Mozilla Root Program (CSV con la columna `PEM` y
   `Trust Bits`). Fuente: <https://www.ccadb.org/resources> (informe «Mozilla
   Included CA Certificate Report» / «CA Certificates with Trust Bits»).
2. Quedate con las filas cuyo `Trust Bits` incluya `Email`.
3. Por cada fila, verificá que el PEM corresponde a la huella publicada:

   ```bash
   openssl x509 -in raiz.pem -outform DER | sha256sum          # == SHA-256 de CCADB
   openssl x509 -in raiz.pem -noout -enddate                    # == not_after (a RFC 3339)
   openssl x509 -in raiz.pem -noout -subject                    # == display_name/owner
   ```

4. Armá cada entrada con `owner`, `display_name`, `trust_bits: ["email"]`,
   `not_after` (RFC 3339) y el `certificate_pem`. Actualizá `version`.

## Mantenimiento (staleness)

CCADB cambia: se agregan y se retiran raíces. Esta lista es una **foto**; que una
ancla siga acá no quiere decir que CCADB la siga incluyendo. La cadencia de
actualización (y si el set completo conviene embeberlo o servirlo como archivo de
datos del paquete, con la cadencia de la ISO) es una decisión de empaquetado
—anclada en la discusión de vasak-mail#100—. Mientras tanto, cada persona puede
importar la raíz de su propia organización desde la ventana.
