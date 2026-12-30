/*
 * Copyright (C) 2017 Genymobile
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! All the texts displayed by this program, in every language.
//!
//! The commands of `gnirehtet` are only in English, but the problems reported by `gnirehtet status` are
//! translated here: see [`translate_problem`].

use crate::status::Problem;
use std::fmt::Display;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Spanish,
}

/// Each key has a text in every language, otherwise this does not compile. `{0}`, `{1}`... are replaced
/// by values.
macro_rules! tables {
    ($($key:ident: $english:expr, $spanish:expr;)*) => {
        pub struct Table { $(pub $key: &'static str,)* }
        static ENGLISH: Table = Table { $($key: $english,)* };
        static SPANISH: Table = Table { $($key: $spanish,)* };
        #[cfg(test)]
        const ENTRIES: &[(&str, &str, &str)] = &[$((stringify!($key), $english, $spanish),)*];
    };
}

tables! {
    // commands
    open: "Open gnirehtet", "Abrir gnirehtet";
    connect: "Connect", "Conectar";
    disconnect: "Disconnect", "Desconectar";
    start_with_windows: "Start with Windows", "Iniciar con Windows";
    quit: "Quit", "Salir";
    back: "Back", "Volver";
    guide: "Setup guide", "Guía de instalación";
    settings: "Settings", "Ajustes";
    journal: "Usage journal", "Diario de uso";

    // global state
    stopped: "Disconnected", "Desconectado";
    starting: "Connecting…", "Conectando…";
    stopping: "Disconnecting…", "Desconectando…";
    no_device: "Waiting for a device", "Esperando un dispositivo";
    all_devices_off: "All the devices are switched off", "Todos los dispositivos están apagados aquí";
    connected_one: "Connected ({0} device)", "Conectado ({0} dispositivo)";
    connected_many: "Connected ({0} devices)", "Conectado ({0} dispositivos)";
    problem: "Problem: {0}", "Problema: {0}";

    // reasons of the problems
    adb_not_found: "adb is not found, open the setup guide", "no se encuentra adb, abre la guía de instalación";
    adb_error: "adb does not work", "adb no funciona";
    relay_not_listening: "the relay server does not answer", "el servidor de gnirehtet no responde";
    unexpected_stop: "gnirehtet stopped unexpectedly", "gnirehtet se detuvo de forma inesperada";
    unauthorized: "accept the USB debugging request on the device", "acepta la depuración por USB en el dispositivo";
    offline: "the device is offline, plug it again", "el dispositivo no responde, vuelve a conectarlo";
    not_installed: "the application is not installed", "la aplicación no está instalada";
    not_compatible: "the version of the application is not the expected one", "la versión de la aplicación no es la esperada";
    vpn_not_started: "the VPN is not started, unlock the device and accept the request", "la VPN no está activa, desbloquea el dispositivo y acepta la solicitud";
    tunnel_missing: "the tunnel is not set up", "el túnel no está configurado";
    no_answer: "the device does not answer", "el dispositivo no responde";
    device_state: "the state of the device is '{0}'", "el estado del dispositivo es «{0}»";
    from_cli: "{0}", "gnirehtet indica «{0}»";
    not_stopped: "the VPN may still be active on {0}: stop it from its notification", "la VPN puede seguir activa en {0}: detenla desde su notificación";
    some_device: "a device", "un dispositivo";

    // main page
    download: "Download", "Descarga";
    upload: "Upload", "Subida";
    session_total: "{0} in this session", "{0} en esta sesión";
    devices: "Devices", "Dispositivos";
    problems: "Problems", "Problemas";
    checking_devices: "Looking for devices…", "Buscando dispositivos…";
    no_device_connected: "No device is connected to this computer", "No hay ningún dispositivo conectado a este equipo";
    devices_unknown: "The devices cannot be checked", "No se pueden comprobar los dispositivos";
    device_connected: "Connected", "Conectado";
    device_connecting: "Connecting…", "Conectando…";
    device_not_connected: "Not connected", "Sin conexión";
    device_off: "Switched off", "Apagado aquí";
    device_off_active: "Switched off, but its VPN is still active", "Apagado aquí, pero su VPN sigue activa";
    device_ready: "Ready", "Listo";
    device_not_ready: "Not ready", "No está listo";
    device_active: "Its VPN is already active", "Su VPN ya está activa";
    on: "{0}: on", "{0}: activado";
    off: "{0}: off", "{0}: desactivado";
    selected: "{0} (selected)", "{0} (seleccionado)";
    original_message: "gnirehtet says: {0}", "Mensaje original de gnirehtet, en inglés: {0}";

    // summary of the problems reported by the command line which are not in PROBLEMS
    summary_adb: "adb is missing or does not work", "Falta adb o no funciona";
    summary_device: "No device is available", "No hay ningún dispositivo disponible";
    summary_relay: "The relay server does not answer", "El servidor de gnirehtet no responde";
    summary_dns: "A DNS server does not answer", "Un servidor DNS no responde";
    summary_device_state: "The device is not usable", "El dispositivo no se puede usar";
    summary_device_answer: "The device does not answer", "El dispositivo no responde";
    summary_client: "The application is not the expected one", "La aplicación del dispositivo no es la esperada";
    summary_tunnel: "The tunnel is not set up", "El túnel no está configurado";
    summary_vpn: "The VPN is not active", "La VPN no está activa";
    summary_other: "gnirehtet reports a problem", "gnirehtet informa de un problema";

    // guide
    guide_intro: "These steps are necessary only once. Each one is checked automatically.", "Estos pasos solo son necesarios una vez. Cada uno se comprueba automáticamente.";
    guide_checking: "Checking this computer…", "Comprobando este equipo…";
    step_adb: "adb is available", "adb está disponible";
    step_device: "The phone is detected", "El teléfono está detectado";
    step_authorize: "The phone accepts this computer", "El teléfono acepta este equipo";
    step_install: "The application is installed", "La aplicación está instalada";
    step_vpn: "The VPN is allowed", "La VPN está permitida";
    step_connect: "Connected", "Conectado";
    step_done: "✓ {0}. {1}", "✓ {0}. {1}";
    step_current: "➜ {0}. {1}", "➜ {0}. {1}";
    step_todo: "○ {0}. {1}", "○ {0}. {1}";
    adb_help: "adb is the tool of Google which communicates with Android phones by USB. It is not on this computer.", "adb es la herramienta de Google que se comunica con los teléfonos Android por USB. No está en este equipo.";
    adb_error_help: "adb is on this computer, but it does not work: {0}", "adb está en este equipo, pero no funciona: {0}";
    adb_offer: "Get adb from Google…", "Obtener adb de Google…";
    adb_offer_note: "Nothing is downloaded before you accept.", "No se descarga nada hasta que lo aceptes.";
    adb_loading: "Preparing…", "Preparando…";
    adb_conditions: "Read this before accepting. It indicates the address, the destination and the license:", "Lee esto antes de aceptar. Indica la dirección, el destino y la licencia (texto original de gnirehtet, en inglés):";
    adb_accept: "Accept the license and download", "Aceptar la licencia y descargar";
    adb_open_license: "Open the license", "Abrir la licencia";
    cancel: "Cancel", "Cancelar";
    adb_installing: "Downloading and installing adb…", "Descargando e instalando adb…";
    adb_failed: "adb could not be installed: {0}", "No se pudo instalar adb: {0}";
    device_help_1: "1. Connect the phone with a USB cable able to transfer data: some of them only charge.", "1. Conecta el teléfono con un cable USB que transfiera datos: algunos solo cargan.";
    device_help_2: "2. Enable the developer options, which are hidden by default. Choose your phone:", "2. Activa las opciones para desarrolladores, que están ocultas. Elige tu teléfono:";
    device_help_3: "3. Enable USB debugging:", "3. Activa la depuración por USB:";
    device_help_4: "If the phone is still not detected, try another cable or USB port, and install the USB driver of its manufacturer.", "Si el teléfono sigue sin aparecer, prueba otro cable u otro puerto USB, e instala el controlador USB de su fabricante.";
    brand_samsung: "Samsung", "Samsung";
    brand_xiaomi: "Xiaomi, Redmi, POCO", "Xiaomi, Redmi, POCO";
    brand_pixel: "Google Pixel", "Google Pixel";
    brand_other: "Another one", "Otro";
    samsung_developer: "Settings > About phone > Software information. Tap “Build number” seven times. The phone may ask for its PIN.", "Ajustes > Acerca del teléfono > Información de software. Toca siete veces «Número de compilación». El teléfono puede pedir su PIN.";
    samsung_debugging: "“Developer options” is now at the very bottom of Settings. Open it and enable “USB debugging”. If the phone refuses, check Settings > Security and privacy > Auto Blocker: this protection of Samsung blocks the commands by USB cable. Switch it on again when you do not use gnirehtet anymore.", "Las opciones de desarrollador aparecen ahora al final de Ajustes. Ábrelas y activa «Depuración por USB». Si el teléfono no lo permite, busca «Auto Blocker» en los ajustes de seguridad y privacidad: esta protección de Samsung bloquea las órdenes por cable USB. Vuelve a activarla cuando dejes de usar gnirehtet.";
    xiaomi_developer: "In Settings, open the page about the phone (“My device” or “About phone”, then “All specs” on some versions). Tap the version of MIUI or HyperOS seven times.", "En Ajustes, abre la página con la información del teléfono (en algunas versiones, también sus especificaciones completas). Toca siete veces la versión de MIUI o de HyperOS.";
    xiaomi_debugging: "The developer options are then in the additional settings, not on the first page. Enable “USB debugging” there. If the application cannot be installed later, also enable the option which allows to install by USB, in the same place: the phone may ask for a Xiaomi account.", "Las opciones para desarrolladores están después en los ajustes adicionales, no en la primera página. Activa ahí la depuración por USB. Si más adelante no se puede instalar la aplicación, activa también, en el mismo sitio, la opción que permite instalar por USB: el teléfono puede pedir una cuenta de Xiaomi.";
    pixel_developer: "Settings > About phone. Tap “Build number” seven times, until “You are now a developer!” is displayed.", "Ajustes > Información del teléfono. Toca siete veces «Número de compilación», hasta que aparezca «¡Ya eres desarrollador!».";
    pixel_debugging: "Settings > System > Developer options: enable “USB debugging”.", "Ajustes > Sistema > Opciones para desarrolladores: activa «Depuración por USB».";
    other_developer: "In Settings, open the page about the phone and look for “Build number” (it may be in a page about the software). Tap it seven times.", "En Ajustes, abre la página con la información del teléfono y busca «Número de compilación» (puede estar en una página sobre el software). Tócalo siete veces.";
    other_debugging: "A page named “Developer options” appears in Settings, often in “System” or at the bottom. Open it and enable “USB debugging”. The names may differ: the search of Settings helps to find them.", "En Ajustes aparece la página «Opciones para desarrolladores», a menudo en «Sistema» o al final. Ábrela y activa «Depuración por USB». Los nombres pueden variar: el buscador de Ajustes ayuda a encontrarlos.";
    all_off_help: "The connected phone is switched off in the main page of this program. Switch it on there to continue.", "El teléfono conectado está apagado en la página principal de este programa. Actívalo allí para continuar.";
    authorize_help: "Unlock the phone. It asks “Allow USB debugging?”: select “Always allow from this computer”, then “Allow”.", "Desbloquea el teléfono. Aparece «¿Permitir depuración por USB?»: marca la opción de permitir siempre desde este equipo y toca «Permitir».";
    authorize_note: "Only accept it for your own computer. If nothing is displayed, unplug the phone and plug it again.", "Acéptalo solo en tu propio equipo. Si no aparece nada, desconecta el teléfono y vuelve a conectarlo.";
    offline_help: "The phone is detected, but it is not usable yet ({0}). Unlock it, unplug it and plug it again.", "El teléfono está detectado, pero todavía no se puede usar ({0}). Desbloquéalo, desconéctalo y vuelve a conectarlo.";
    install_help: "The gnirehtet application must be installed on the phone. It is the file gnirehtet.apk of this directory: nothing is downloaded.", "Hay que instalar la aplicación gnirehtet en el teléfono. Es el archivo gnirehtet.apk de esta carpeta: no se descarga nada.";
    install_note: "Google Play Protect may display a warning, because the application does not come from Google Play. This is expected. If you trust this program, choose to install it anyway.", "Google Play Protect puede mostrar un aviso, porque la aplicación no viene de Google Play. Es lo esperado. Si confías en este programa, elige instalarla de todas formas.";
    install: "Install and connect", "Instalar y conectar";
    installing: "Installing… Look at the screen of the phone.", "Instalando… Mira la pantalla del teléfono.";
    vpn_help: "Unlock the phone. Android displays “Connection request”: gnirehtet wants to set up a VPN connection. Accept it. Recent versions of Android first ask whether gnirehtet may send notifications: it works with both answers.", "Desbloquea el teléfono. Android muestra «Solicitud de conexión»: gnirehtet quiere configurar una conexión VPN. Acéptala. Las versiones recientes de Android preguntan antes si gnirehtet puede enviar notificaciones: funciona con las dos respuestas.";
    vpn_note: "This VPN only sends the traffic of the phone to this computer by the cable. The message of Android about monitoring the traffic is the same for all the VPNs.", "Esta VPN solo envía el tráfico del teléfono a este equipo por el cable. El mensaje de Android sobre supervisar el tráfico es el mismo para todas las VPN.";
    ask_again: "Ask again", "Volver a pedirlo";
    connect_help: "Everything is ready.", "Todo está listo.";
    last_error: "Last error of gnirehtet: {0}", "Último error de gnirehtet: {0}";
    guide_done: "Your phone uses the Internet connection of this computer.", "Tu teléfono usa la conexión a Internet de este equipo.";
    guide_done_note: "Next time, plug the phone and choose Connect. This guide remains available from the menu of the icon.", "La próxima vez, conecta el teléfono y elige Conectar. Esta guía sigue disponible en el menú del icono.";
    finish: "Finish", "Terminar";

    // settings
    general: "General", "General";
    reconnect_at_start: "Reconnect when this program starts", "Volver a conectar al abrir el programa";
    reconnect_note: "Only if it was connected when you closed it.", "Solo si estaba conectado al cerrarlo.";
    language: "Language", "Idioma";
    language_windows: "Same as Windows", "El de Windows";
    language_english: "English", "English";
    language_spanish: "Español", "Español";
    connection: "Connection", "Conexión";
    dns: "DNS servers", "Servidores DNS";
    dns_automatic: "Automatic (the ones of this computer)", "Automático (los de este equipo)";
    dns_custom: "Use these ones, separated by commas:", "Usar estos, separados por comas:";
    ipv6: "Use IPv6", "Usar IPv6";
    ipv6_note: "It requires IPv6 connectivity on this computer. Otherwise, only IPv4 is used.", "Requiere que este equipo tenga conexión IPv6. Si no, solo se usa IPv4.";
    ipv6_unavailable: "This computer has no IPv6 connectivity, so only IPv4 will be used ({0}).", "Este equipo no tiene conexión IPv6, así que solo se usará IPv4 ({0}).";
    ipv6_available: "This computer has IPv6 connectivity.", "Este equipo tiene conexión IPv6.";
    use_journal: "Record a usage journal", "Guardar un diario de uso";
    use_journal_note: "Statistics kept on this computer, without any address or name.", "Estadísticas guardadas en este equipo, sin direcciones ni nombres.";
    advanced: "Advanced settings", "Ajustes avanzados";
    port: "Port of this computer (31416 if empty):", "Puerto de este equipo (31416 si está vacío):";
    routes: "Only redirect these networks, separated by commas (all of them if empty):", "Redirigir solo estas redes, separadas por comas (todas si está vacío):";
    save: "Save", "Guardar";
    saving: "Checking…", "Comprobando…";
    saved: "Saved.", "Guardado.";
    saved_for_later: "Saved. It will be used at the next connection.", "Guardado. Se usará en la próxima conexión.";
    refused: "Not saved. gnirehtet refuses these values:", "No se ha guardado. gnirehtet no acepta estos valores (mensaje original, en inglés):";
    confirm_restart: "To use these settings, the connection must be interrupted for a few seconds.", "Para usar estos ajustes hay que interrumpir la conexión unos segundos.";
    reconnect_now: "Save and reconnect", "Guardar y reconectar";
    apply_later: "Save for later", "Guardar para después";

    // journal
    last_7_days: "Last 7 days", "Últimos 7 días";
    whole_journal: "Everything", "Todo";
    journal_loading: "Reading the journal…", "Leyendo el diario…";
    journal_empty: "Nothing is recorded for this period.", "No hay nada registrado en este periodo.";
    journal_disabled: "The journal is disabled in the settings.", "El diario está desactivado en los ajustes.";
    period: "Period", "Periodo";
    range: "{0} – {1}", "{0} – {1}";
    connected_time: "Time connected", "Tiempo conectado";
    reconnections: "Reconnections", "Reconexiones";
    reconnection_times: "{0} (median {1}, maximum {2})", "{0} (mediana {1}, máximo {2})";
    downloaded: "Downloaded", "Descargado";
    uploaded: "Uploaded", "Subido";
    volume: "{0} (peak {1})", "{0} (pico {1})";
    resent: "Packets sent again", "Paquetes reenviados";
    resent_count: "{0} of {1} ({2} %)", "{0} de {1} ({2} %)";
    errors: "Errors", "Errores";
    no_error: "None", "Ninguno";
    by_day: "By day", "Por día";
    column_period: "Period", "Periodo";
    column_connected: "Connected", "Conectado";
    column_down: "Down", "Bajada";
    column_up: "Up", "Subida";
    column_cuts: "Cuts", "Cortes";
    local_time: "The dates are in the time of this computer. The journal starts a new day at 00:00 UTC, which is {0} here.", "Las fechas están en la hora de este equipo. El diario empieza un día nuevo a las 00:00 UTC, que aquí son las {0}.";
    months: "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec", "ene feb mar abr may jun jul ago sep oct nov dic";
    date: "{1} {0}, {2}", "{0} {1}, {2}";
    decimal_separator: ".", ",";

    // notifications and errors
    already_running: "gnirehtet is already running here.", "gnirehtet ya se está ejecutando aquí.";
    no_local_appdata: "The variable LOCALAPPDATA is not defined", "La variable LOCALAPPDATA no está definida";
    missing_program: "{0}.\n\nThis program only controls gnirehtet: keep it in the same directory as gnirehtet.exe and gnirehtet.apk.", "{0}.\n\nEste programa solo controla gnirehtet: debe estar en la misma carpeta que gnirehtet.exe y gnirehtet.apk.";
    missing_file: "{0} is missing", "Falta {0}";
    program_not_found: "Cannot find this program: {0}", "No se encuentra este programa: {0}";
    directory_error: "Cannot use the directory {0}: {1}", "No se puede usar la carpeta {0}: {1}";
    load_settings_error: "Cannot read the settings: {0}", "No se pueden leer los ajustes: {0}";
    save_settings_error: "Could not save the settings: {0}", "No se pudieron guardar los ajustes: {0}";
    change_setting_error: "Could not change this setting: {0}", "No se pudo cambiar este ajuste: {0}";
    window_error: "Cannot create a window: {0}", "No se puede crear una ventana: {0}";
    start_error: "could not start gnirehtet: {0}", "no se pudo iniciar gnirehtet: {0}";
    status_error: "could not check the state: {0}", "no se pudo comprobar el estado: {0}";
    timeout: "it does not answer", "no responde";
    invalid_report: "invalid report", "informe no válido";
    unsupported_version: "this version of gnirehtet is not supported", "esta versión de gnirehtet no es compatible";
    command_failed: "gnirehtet {0} failed ({1})", "gnirehtet {0} falló ({1})";
}

/// The problems reported by `gnirehtet status`, in Spanish: the `code`, the message and the hint, which
/// may be empty. `{0}`, `{1}`... are replaced by `args`. The original texts are the English ones (see
/// `checks.rs`).
const PROBLEMS: &[(&str, &str, &str)] = &[
    ("adb_not_found", "No se encuentra adb en este equipo", "Abre la guía de instalación para obtenerlo, o ejecuta `gnirehtet install-adb`"),
    ("adb_variable_invalid", "No se encuentra adb: la variable de entorno ADB contiene «{0}», que no es un programa", "Corrígela, o quítala para que adb se busque en los sitios habituales"),
    ("adb_failed", "adb devolvió un error: {0}", ""),
    ("adb_timeout", "adb no respondió en {0} segundos", "Desenchufa el teléfono y vuelve a enchufarlo, o reinicia adb con `adb kill-server`"),
    ("no_device", "No hay ningún teléfono disponible", "Revisa el cable USB y que la depuración por USB esté activada (consulta `adb devices`)"),
    ("device_unauthorized", "El teléfono todavía no acepta este equipo", "Acepta la solicitud de depuración por USB en el teléfono"),
    ("device_offline", "El teléfono está detectado, pero no responde (estado «offline»)", "Desenchúfalo y vuelve a enchufarlo"),
    ("device_no_permissions", "Este equipo no tiene permiso para usar el teléfono", ""),
    ("device_not_found", "adb no encuentra este teléfono", ""),
    ("device_state", "El teléfono no se puede usar: su estado es «{0}»", ""),
    ("device_no_answer", "El teléfono no responde a adb", "Desenchúfalo y vuelve a enchufarlo"),
    ("client_not_installed", "La aplicación no está instalada en el teléfono", "Ejecuta `gnirehtet install`"),
    ("client_version", "La aplicación del teléfono tiene el código de versión {0} (se espera el {1})", "Ejecuta `gnirehtet install`"),
    ("tunnel_missing", "El túnel no está configurado (se pierde al desenchufar el teléfono)", "Ejecuta `gnirehtet tunnel`"),
    ("tunnel_port", "El túnel apunta al puerto {0} en lugar del puerto {1}", "Ejecuta `gnirehtet tunnel` (con la misma opción -p que el servidor)"),
    ("relay_not_listening", "El servidor de gnirehtet no escucha en el puerto {0}", "Ejecuta `gnirehtet relay` (o `gnirehtet run`) y déjalo abierto"),
    ("vpn_inactive", "La VPN no está activa en el teléfono", "Ejecuta `gnirehtet start` y acepta la solicitud de conexión en el teléfono"),
    ("dns_no_answer", "El servidor DNS {0} no responde desde este equipo", "Puede estar bloqueado en esta red: indica en los ajustes servidores DNS accesibles (opción -d)"),
];

pub const NAME: &str = "gnirehtet";
/// Displayed instead of an unknown value.
pub const UNKNOWN: &str = "–";

#[cfg(not(test))]
static IS_SPANISH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// each test has its own language
#[cfg(test)]
thread_local!(static IS_SPANISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Change the language of the whole program.
pub fn set_language(language: Language) {
    let spanish = language == Language::Spanish;
    #[cfg(not(test))]
    IS_SPANISH.store(spanish, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    IS_SPANISH.set(spanish);
}

pub fn language() -> Language {
    #[cfg(not(test))]
    let spanish = IS_SPANISH.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    let spanish = IS_SPANISH.get();
    if spanish {
        Language::Spanish
    } else {
        Language::English
    }
}

/// Return the texts in the current language.
pub fn t() -> &'static Table {
    match language() {
        Language::English => &ENGLISH,
        Language::Spanish => &SPANISH,
    }
}

/// Replace `{0}`, `{1}`... The values are never interpreted, even if they contain braces.
pub fn fill(template: &str, values: &[&dyn Display]) -> String {
    let mut text = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        text.push_str(before);
        let (index, after) = after.split_once('}').expect("invalid template");
        let index: usize = index.parse().expect("invalid template");
        text.push_str(&values[index].to_string());
        rest = after;
    }
    text.push_str(rest);
    text
}

/// Return the message and the hint in the current language.
///
/// Return `None` if the original ones must be displayed: in English, or if the problem is not known
/// (it is reported by a more recent version of the command line).
pub fn translate_problem(problem: &Problem) -> Option<(String, Option<String>)> {
    if language() == Language::English {
        return None;
    }
    let (_, message, hint) = PROBLEMS.iter().find(|(code, ..)| *code == problem.code)?;
    if message.matches('{').count() != problem.args.len() {
        return None;
    }
    let args: Vec<_> = problem.args.iter().map(|arg| arg as &dyn Display).collect();
    let hint = Some(hint.to_string()).filter(|hint| !hint.is_empty());
    Some((fill(message, &args), hint))
}

/// What a problem reported by the command line is about, if it is not translated.
///
/// In another language than English, this summary is displayed first, then the original message, which
/// is introduced as such. In English, the original message is sufficient.
pub fn problem_summary(id: &str) -> Option<&'static str> {
    if language() == Language::English {
        return None;
    }
    let t = t();
    Some(match id {
        "adb" => t.summary_adb,
        "device" => t.summary_device,
        "relay" => t.summary_relay,
        "dns" => t.summary_dns,
        "device_state" => t.summary_device_state,
        "device_answer" => t.summary_device_answer,
        "client" => t.summary_client,
        "tunnel" => t.summary_tunnel,
        "vpn" => t.summary_vpn,
        _ => t.summary_other,
    })
}

pub fn connected(count: usize, issue: Option<&str>) -> String {
    let template = if count == 1 {
        t().connected_one
    } else {
        t().connected_many
    };
    let mut text = fill(template, &[&count]);
    if let Some(issue) = issue {
        text.push_str(&format!(". {}", issue));
    }
    text
}

/// The name of a device, with its serial if several ones have the same name.
pub fn device_with_serial(name: &str, serial: &str) -> String {
    format!("{} ({})", name, serial)
}

/// Read by the screen readers for a switch.
pub fn switch(name: &str, on: bool) -> String {
    fill(if on { t().on } else { t().off }, &[&name])
}

pub fn about_device(device: &str, message: &str) -> String {
    format!("{}: {}", device, message)
}

pub fn session_total(bytes: u64) -> String {
    fill(t().session_total, &[&size(bytes)])
}

pub fn speed(bytes_per_second: u64) -> String {
    format!("{}/s", size(bytes_per_second))
}

pub fn decimal(value: f64, digits: usize) -> String {
    format!("{:.*}", digits, value).replace('.', t().decimal_separator)
}

pub fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{} B", bytes);
    }
    let mut value = bytes as f64 / 1000.0;
    if value < 999.5 {
        return format!("{:.0} KB", value);
    }
    for unit in ["MB", "GB"] {
        value /= 1000.0;
        if value < 999.95 {
            return format!("{} {}", decimal(value, 1), unit);
        }
    }
    format!("{} TB", decimal(value / 1000.0, 1))
}

pub fn duration(seconds: u64) -> String {
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if hours > 0 {
        format!("{} h {:02} min", hours, minutes)
    } else if minutes > 0 {
        format!("{} min {:02} s", minutes, seconds % 60)
    } else {
        format!("{} s", seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .map(|part| part.split_once('}').expect("unclosed brace").0)
            .collect()
    }

    /// A missing key does not compile, so only the content has to be checked.
    #[test]
    fn same_placeholders_in_all_languages() {
        for (key, english, spanish) in ENTRIES {
            assert!(!english.is_empty() && !spanish.is_empty(), "{}", key);
            let expected = placeholders(english);
            assert_eq!(expected, placeholders(spanish), "{}", key);
            // they are numbered from 0, without any gap
            for (i, placeholder) in expected.iter().enumerate() {
                assert_eq!(i.to_string(), *placeholder, "{}", key);
            }
        }
    }

    /// A text which is not translated is probably an oversight.
    #[test]
    fn translated() {
        let same: Vec<_> = ENTRIES
            .iter()
            .filter(|(_, english, spanish)| english == spanish)
            .map(|(key, ..)| *key)
            .collect();
        let expected = [
            "step_done",
            "step_current",
            "step_todo",
            "brand_samsung",
            "brand_xiaomi",
            "brand_pixel",
            "general",
            "language_english",
            "language_spanish",
            "range",
        ];
        assert_eq!(expected[..], same[..]);
    }

    /// The tests of the command line check that this file contains all the possible problems.
    #[test]
    fn all_problems_are_translated() {
        let expected: BTreeSet<_> = include_str!("../../testdata/status/problem-codes.txt")
            .lines()
            .map(String::from)
            .collect();
        let actual: BTreeSet<_> = PROBLEMS
            .iter()
            .map(|(code, message, _)| format!("{} {}", code, placeholders(message).len()))
            .collect();
        assert_eq!(expected, actual);
        assert_eq!(expected.len(), PROBLEMS.len());
        for (code, message, hint) in PROBLEMS {
            for (i, placeholder) in placeholders(message).iter().enumerate() {
                assert_eq!(i.to_string(), *placeholder, "{}", code);
            }
            assert!(!message.is_empty() && !hint.contains('{'), "{}", code);
        }
    }

    #[test]
    fn translate_problems() {
        let mut problem = Problem {
            code: "adb_timeout".to_string(),
            args: vec!["10".to_string()],
            ..Problem::default()
        };
        assert_eq!(None, translate_problem(&problem));
        set_language(Language::Spanish);
        let (message, hint) = translate_problem(&problem).unwrap();
        assert_eq!("adb no respondió en 10 segundos", message);
        assert_eq!(
            "Desenchufa el teléfono y vuelve a enchufarlo, o reinicia adb con `adb kill-server`",
            hint.unwrap()
        );
        // the original message must be displayed
        problem.args.clear();
        assert_eq!(None, translate_problem(&problem));
        problem.code = "added_later".to_string();
        assert_eq!(None, translate_problem(&problem));
    }

    #[test]
    fn months() {
        for table in [&ENGLISH, &SPANISH] {
            assert_eq!(12, table.months.split(' ').count());
        }
    }

    #[test]
    fn values_are_not_interpreted() {
        assert_eq!("b {0} a", fill("{1} {0}", &[&"a", &"b {0}"]));
    }

    #[test]
    fn change_language() {
        assert_eq!("Connected (2 devices)", connected(2, None));
        assert_eq!(None, problem_summary("vpn"));
        set_language(Language::Spanish);
        assert_eq!("Conectado (1 dispositivo). x", connected(1, Some("x")));
        assert_eq!("21,5 MB/s", speed(21_500_000));
        assert_eq!(Some("La VPN no está activa"), problem_summary("vpn"));
        // an identifier added later
        assert_eq!(Some(t().summary_other), problem_summary("unknown"));
    }

    #[test]
    fn sizes() {
        for (bytes, expected) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1 KB"),
            (23_400, "23 KB"),
            (999_499, "999 KB"),
            (999_500, "1.0 MB"),
            (23_449_000, "23.4 MB"),
            (999_949_999, "999.9 MB"),
            (999_950_000, "1.0 GB"),
            (5_000_000_000_000, "5.0 TB"),
        ] {
            assert_eq!(expected, size(bytes), "{}", bytes);
        }
    }

    #[test]
    fn durations() {
        assert_eq!("59 s", duration(59));
        assert_eq!("1 min 05 s", duration(65));
        assert_eq!("27 h 02 min", duration(27 * 3600 + 125));
    }
}
