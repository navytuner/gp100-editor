# Valeton GP-100 Editor (Rust)

A native desktop editor for the pedalboard Valeton GP-100. The Rust application uses eGUI for its interface and communicates with the pedal over paired MIDI input/output ports.

## Run

```sh
cargo run
```

Connect the GP-100 over USB, select its paired MIDI device, and choose **Connect**. Use the FACTORY/USER selector and patch buttons to choose F01–F99 or P01–P99. The MIDI activity log also updates the selected patch when the pedal reports a patch change.

Run the protocol and catalog tests with:

```sh
cargo test
```

## Supported controls

- MIDI device discovery, paired input/output connection, and received-message logging
- Patch-selection buttons (User and fabric)
- PRE, DST, AMP, NR, CAB, EQ, MOD, DLY, and RVB blocks
- Effect type, block enable, and per-effect parameter controls
- SysEx command encoding for the patch/effect operations above

## Limitations

This version sends the known commands represented in the existing Python prototype based on the "gp100-editor" repo. Received SysEx is shown in the activity log only; the Rust app does not yet parse device state or synchronize the UI from pedal readback. Patch/master volume and full patch browsing are not included because their device behavior is not established in the supported protocol.

---

# README (ESPAÑOL)
# Editor para Valeton GP-100 (Rust)

Un editor de escritorio nativo para la pedalera Valeton GP-100. Esta aplicación, desarrollada en Rust, utiliza eGUI para su interfaz y se comunica con el pedal a través de puertos de entrada y salida MIDI vinculados.

## Ejecución

```sh
cargo run
```

Conecta el GP-100 mediante USB, selecciona el dispositivo MIDI correspondiente y pulsa **Connect** (Conectar). Utiliza el selector FACTORY/USER (Fábrica/Usuario) y los botones de *patch* (ajuste/preset) para elegir entre F01–F99 o P01–P99. El registro de actividad MIDI también actualiza el *patch* seleccionado cuando el pedal notifica un cambio de *patch*.

Ejecuta las pruebas del protocolo y del catálogo mediante:

```sh
cargo test
```

## Controles compatibles

- Detección de dispositivos MIDI, conexión de entrada/salida y registro de mensajes recibidos.
- Selección de *patches* (Usuario y fabrica).
- Bloques: PRE, DST, AMP, NR, CAB, EQ, MOD, DLY y RVB.
- Controles para el tipo de efecto, activación/desactivación de bloques y parámetros específicos de cada efecto.
- Codificación de comandos SysEx para las operaciones de *patches* y efectos mencionadas anteriormente.

## Limitaciones

Esta versión envía los comandos conocidos que ya estaban implementados en el prototipo original en Python basado en el repositorio "gp100-editor". Los mensajes SysEx recibidos solo aparecen en el registro de actividad; la aplicación en Rust aún no analiza el estado del dispositivo ni sincroniza la interfaz de usuario basándose en la información devuelta por el pedal. El control de volumen general (*master volume*) y la navegación completa por todos los *patches* no están incluidos, ya que su comportamiento en el dispositivo no está definido en el protocolo compatible.