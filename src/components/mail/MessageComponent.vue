<script lang="ts" setup>
import { invoke } from '@tauri-apps/api/core';
import { save as guardarDialogo } from '@tauri-apps/plugin-dialog';
import { useI18n } from '@vasakgroup/tauri-plugin-i18n';
import {
	ActionButton,
	AlertMessage,
	EmptyState,
	ListRow,
	LoadingState,
	Panel,
	RevealTransition,
} from '@vasakgroup/vue-libvasak';
import { computed, nextTick, ref, watch } from 'vue';
import AuthBadges from '@/components/mail/AuthBadges.vue';
import MomentPicker from '@/components/mail/MomentPicker.vue';
import PgpBadges from '@/components/mail/PgpBadges.vue';
import SmimeBadges from '@/components/mail/SmimeBadges.vue';
import type { Abierto, Adjunto, Resumen } from '@/composables/use-correo';
import { usePreferencias } from '@/composables/use-preferencias';
import { describeAutenticacion } from '@/tools/autenticacion';
import { claveDe } from '@/tools/bandeja';
import { enlacesEngañosos } from '@/tools/enlaces';
import { coloresDelTema, conLasImagenes, documentoDe } from '@/tools/formato';
import { interpolar } from '@/tools/interpolar';
import { type Pane, paneVisibility } from '@/tools/panes';
import { describePgp } from '@/tools/pgp';
import { describeSmime, visibleAttachments } from '@/tools/smime';

const props = defineProps<{
	/** Cuál de los tres paneles se ve. Sólo importa en una ventana angosta. */
	panel: Pane;
	abierto: Resumen | null;
	cuerpo: Abierto | null;
	cargando: boolean;
}>();
// El mensaje entero y no su `uid`: quien lo reciba necesita saber de qué cuenta
// y de qué carpeta salió, porque en la bandeja combinada el número solo no
// alcanza para encontrarlo. Ver `tools/bandeja.ts`.
const emit = defineEmits<{
	marcarLeido: [mensaje: Resumen];
	responder: [];
	archive: [];
	delete: [];
	posponer: [cuando: Date];
	volver: [];
}>();

const { t, locale } = useI18n();

/**
 * Si se está mirando el formato o el texto pelado.
 *
 * El formato cuando lo hay, que es lo que la gente espera de un correo. La vista
 * de texto se queda como opción y **no desaparece**: es la que sirve cuando un
 * mensaje se ve raro, o cuando no se le tiene confianza a quien lo mandó.
 */
const { vistaPorOmision } = usePreferencias();

const conFormato = ref(vistaPorOmision.value === 'formato');

// Al cambiar de mensaje se vuelve a la vista de siempre. Que la elección se
// pegue al siguiente haría que un mensaje se viera distinto sin motivo
// aparente, y nadie recordaría haberlo pedido.
watch(
	() => props.abierto,
	() => {
		conFormato.value = vistaPorOmision.value === 'formato';
		// Las imágenes son del mensaje que estaba: dejarlas haría que el
		// siguiente apareciera con imágenes que nadie pidió para él.
		imagenes.value = new Map();
		falloAlTraer.value = 0;
	}
);

/**
 * Lo que hay que decir del S/MIME del mensaje. La firma suelta (`smime.p7s`)
 * no entra en los adjuntos: es un archivo más en todo correo firmado y nadie
 * quiere abrirlo.
 */
const smime = computed(() => describeSmime(props.cuerpo?.smime, props.cuerpo?.adjuntos ?? []));
const pgp = computed(() => describePgp(props.cuerpo?.pgp));
/** Si el cuerpo no se dibuja: cifrado, sea S/MIME o PGP, que no se pudo abrir. */
const bodyHidden = computed(() => smime.value.bodyHidden || pgp.value.bodyHidden);
const attachments = computed(() => visibleAttachments(props.cuerpo?.adjuntos ?? []));

/**
 * Lo que hay que decir de la autenticación del remitente (SPF/DKIM/DMARC) que
 * informó el servidor. `authenticated` lo dice un distintivo; `suspicious` —un
 * remitente falsificado— lo dice un aviso al lado del remitente. Ver
 * `tools/autenticacion.ts`.
 */
const autenticacion = computed(() =>
	describeAutenticacion(props.cuerpo?.authentication, props.cuerpo?.trusted_authserv_id)
);

/** El formato del mensaje abierto, si trajo alguno. */
const formato = computed(() => props.cuerpo?.con_formato ?? null);

/**
 * Los enlaces del cuerpo con formato cuyo destino no es el que aparentan. Sólo
 * cuando se mira la vista con formato: el texto pelado no interpreta enlaces.
 * Ver `tools/enlaces.ts`.
 */
const enlaces = computed(() =>
	conFormato.value && formato.value ? enlacesEngañosos(formato.value.html) : []
);

/**
 * Las imágenes que se trajeron, por dirección.
 *
 * Se vacía al cambiar de mensaje: son de ése. Y no se guarda nada entre
 * mensajes a propósito — que una imagen quede cargada para el próximo correo del
 * mismo remitente es una preferencia, y no hay dónde guardarla todavía.
 */
const imagenes = ref(new Map<string, string>());
const trayendo = ref(false);
const falloAlTraer = ref(0);

/**
 * Trae las imágenes que el servicio había bloqueado.
 *
 * **Sólo cuando alguien aprieta el botón.** Una imagen que se carga sola es el
 * aviso al remitente de que el mensaje se abrió, cuándo y desde qué conexión;
 * todo el trabajo de bloquearlas no serviría de nada si esto pasara solo.
 *
 * Las trae el servicio, no esta ventana: ver `imagenes.rs` del sincronizador.
 */
async function mostrarLasImagenes() {
	const saneado = formato.value;
	if (!saneado || trayendo.value) {
		return;
	}
	trayendo.value = true;
	falloAlTraer.value = 0;

	const traidas = new Map<string, string>();
	let fallaron = 0;

	// Una por una y no todas a la vez: son peticiones a servidores ajenos, y
	// veinte en paralelo desde el servicio es una ráfaga que además llama la
	// atención de cualquiera que mire el tráfico.
	for (const direccion of direccionesDe(saneado.html)) {
		try {
			const imagen = await invoke<{ tipo: string; base64: string }>('traer_imagen', {
				url: direccion,
			});
			traidas.set(direccion, `data:${imagen.tipo};base64,${imagen.base64}`);
		} catch (e) {
			// Una que falla no impide ver las otras. No se muestra el error de
			// cada una: son direcciones de un desconocido y lo único accionable
			// es cuántas no se pudieron.
			console.error('no se pudo traer una imagen del mensaje', e);
			fallaron += 1;
		}
	}

	imagenes.value = traidas;
	falloAlTraer.value = fallaron;
	trayendo.value = false;
}

/** Las direcciones que el saneador guardó, en orden y sin repetir. */
function direccionesDe(html: string): string[] {
	const encontradas = new Set<string>();
	for (const coincidencia of html.matchAll(/\bdata-vsk-src="([^"]*)"/gi)) {
		encontradas.add(coincidencia[1].replace(/&quot;/g, '"').replace(/&amp;/g, '&'));
	}
	return [...encontradas];
}

/**
 * El documento que va adentro del contenedor aislado.
 *
 * Los colores se leen del tema en cada mensaje: un documento aislado no hereda
 * nada, y sin esto el mensaje sale blanco en una ventana oscura.
 */
const documento = computed(() => {
	const saneado = formato.value;
	if (!saneado) {
		return '';
	}
	const conImagenes = imagenes.value.size > 0;
	const cuerpo = conImagenes ? conLasImagenes(saneado.html, imagenes.value) : saneado.html;
	// La política se abre a `data:` **sólo** cuando hay algo que mostrar, y
	// nunca a la red: ver `tools/formato.ts`.
	return documentoDe(cuerpo, coloresDelTema(document.documentElement), conImagenes);
});

function blockedImages(count: number): string {
	return interpolar(t('mensaje.imagenesBloqueadas'), count);
}

/**
 * El botón de volver, para mandarle el foco al abrir un mensaje.
 *
 * Se esconde cuando entran los tres paneles (`@three-panes/panes:hidden`), o
 * sea que en una ventana ancha no se dibuja — y enfocar algo que no se dibuja
 * no hace nada. Eso es lo que hace que esto no necesite preguntar el ancho de
 * la ventana: en ancho, donde la lista sigue a la vista y moverle el foco a
 * alguien sería quitárselo a la lista, la llamada es inocua; en angosto, donde
 * el mensaje reemplazó a la lista, el foco lo sigue.
 *
 * Es el `ActionButton` de la librería: el `<button>` es su `$el`.
 */
const backButton = ref<InstanceType<typeof ActionButton> | null>(null);

/**
 * Los adjuntos que se están bajando, por su número de parte.
 *
 * Un conjunto y no uno solo: con dos guardados en curso, el segundo pisaba al
 * primero y el `finally` del que terminara antes desbloqueaba los dos botones
 * mientras el otro seguía viajando.
 */
const guardando = ref<Set<string>>(new Set());
/** Lo último que pasó al guardar: dónde quedó, o qué falló. */
const avisoGuardar = ref('');

/**
 * Baja un adjunto y lo guarda donde la persona elija.
 *
 * **El nombre del mensaje es una sugerencia.** Llega saneado del servicio —sin
 * separadores de ruta, sin `..`— pero aun así sólo se propone: el destino lo
 * elige la persona en el diálogo del sistema, que es lo que hace que la ruta
 * sea suya. Ver `adjuntos.rs` del sincronizador.
 */
async function guardar(adjunto: Adjunto) {
	if (!props.abierto) {
		return;
	}
	avisoGuardar.value = '';

	// **De qué mensaje es, antes de abrir el diálogo.** Elegir el destino puede
	// tardar lo que tarde, y mientras tanto se puede cambiar de mensaje con un
	// clic o con la tecla `j`. Leer `props.abierto` después pediría el número de
	// parte de este adjunto con la identidad del mensaje nuevo: se bajaría otro
	// archivo y se escribiría en el destino que se acaba de elegir.
	const de = {
		accountId: props.abierto.account_id,
		casilla: props.abierto.casilla,
		uid: props.abierto.uid,
	};

	let destino: string | null;
	try {
		destino = await guardarDialogo({ defaultPath: adjunto.nombre });
	} catch (e) {
		avisoGuardar.value = String(e);
		return;
	}
	if (!destino) {
		return;
	}

	// Sobre una copia: Vue no ve una mutación de un `Set` en su lugar, y los
	// botones no se enterarían de que hay algo en curso.
	guardando.value = new Set(guardando.value).add(adjunto.parte);
	try {
		const recortado = await invoke<boolean>('guardar_adjunto', {
			...de,
			parte: adjunto.parte,
			destino,
		});
		// Si puede estar cortado se dice. Guardar un archivo incompleto sin
		// avisar deja algo que no abre ningún programa y ninguna explicación.
		avisoGuardar.value = recortado
			? t('mensaje.guardadoCortado')
			: interpolar(t('mensaje.guardadoEn'), destino);
	} catch (e) {
		avisoGuardar.value = String(e);
	} finally {
		const quedan = new Set(guardando.value);
		quedan.delete(adjunto.parte);
		guardando.value = quedan;
	}
}

function focusBack() {
	if (!props.abierto) return;
	(backButton.value?.$el as HTMLElement | undefined)?.focus();
}

watch(
	() => props.abierto,
	async () => {
		await nextTick();
		focusBack();
	}
);

// Con `out-in` el botón del mensaje nuevo se monta después de la salida del
// anterior: el `watch` de arriba lo busca antes y no lo encuentra.
watch(backButton, (boton) => {
	if (boton) focusBack();
});

const cuando = computed(() => {
	const fecha = props.abierto?.fecha;
	if (!fecha) {
		return t('lista.sinFecha');
	}
	const momento = new Date(fecha);
	if (Number.isNaN(momento.getTime())) {
		return t('lista.sinFecha');
	}
	return new Intl.DateTimeFormat(locale.value, {
		dateStyle: 'full',
		timeStyle: 'short',
	}).format(momento);
});
</script>

<template>
  <Panel
    as="section"
    padding="none"
    scroll
    class="flex-1"
    :class="paneVisibility('message', panel)">
    <!-- `out-in` y no a la vez: los dos contenidos son hermanos de una columna y,
         juntos, se apilarían un momento. Cambiar de mensaje no parpadea: `abrir`
         deja el cuerpo en `null` y `cargando` en `true` en el mismo paso en que
         cambia `abierto`, así que lo que entra ya trae su estado de carga, y lo
         que sale conserva lo que se estaba leyendo (Vue no lo vuelve a dibujar).
         Con la clave por mensaje y no por valor suelto: ver `claveDe`.

         El foco al botón de volver lo reintenta `focusBack` cuando el botón
         existe de verdad (ver el `watch` de `backButton`): el de `abierto`
         corre cuando todavía está el contenido anterior. -->
    <RevealTransition mode="out-in">
      <EmptyState v-if="!abierto" size="sm" icon="" :title="t('mensaje.elegiUno')" />

      <div v-else :key="claveDe(abierto)" class="flex min-h-0 flex-1 flex-col">
        <header class="flex flex-col gap-1 border-ui-line-weak border-b p-4">
          <!-- Sólo en angosto: cuando entran los tres la lista está al lado y no
               hay de dónde volver. Un botón que no lleva a ningún lado confunde. -->
          <ActionButton
            ref="backButton"
            :label="t('mensaje.volver')"
            variant="ghost"
            size="sm"
            icon="go-previous-symbolic"
            class="-ml-2 mb-1 self-start @three-panes/panes:hidden"
            @click="emit('volver')" />
          <h1 class="break-words font-title text-lg">{{ abierto.asunto || t('lista.sinAsunto') }}</h1>
          <p class="break-words text-body-s">
            <span class="text-tx-muted">{{ t('mensaje.de') }}: </span>
            <span>{{ abierto.de }}</span>
            <!-- La dirección **siempre**, al lado del nombre y no en su lugar.
                 Ponerse de nombre «soporte@banco.com» y escribir desde otra
                 dirección es el fraude más común que hay, y mostrar sólo el
                 nombre es exactamente lo que lo hace funcionar. Va en un tono
                 distinto para que se lea como lo que es: el dato, no la firma. -->
            <span class="text-tx-muted">&lt;{{ abierto.direccion }}&gt;</span>
          </p>
          <p class="text-body-xs text-tx-muted">
            <span>{{ t('mensaje.cuando') }}: </span>{{ cuando }}
          </p>

          <!-- Con el cuerpo traído, que es de donde sale: la lectura de la lista
               no verifica ni descifra nada. -->
          <SmimeBadges v-if="cuerpo" :view="smime" />
          <PgpBadges v-if="cuerpo" :view="pgp" />

          <!-- El remitente autenticado. Es un distintivo positivo y sólo aparece
               cuando la cabecera se pudo atar al servidor de la cuenta (su
               `authserv-id` coincide) y DMARC pasó: eso es lo que lo hace no
               falsificable. Ver `tools/autenticacion.ts`. -->
          <AuthBadges v-if="cuerpo && autenticacion.verdict === 'authenticated'" />

          <!-- El remitente falsificado. No es un distintivo: es un aviso, y va
               acá, pegado al remitente que pone en duda. DMARC comprueba que el
               dominio del `From` esté alineado; que falle es la señal de que
               alguien se está haciendo pasar por ese dominio. Ver
               `tools/autenticacion.ts`. -->
          <AlertMessage
            v-if="cuerpo && autenticacion.verdict === 'suspicious'"
            tone="warning"
            icon="dialog-warning-symbolic"
            class="mt-1">
            {{ t('autenticacion.falsificado') }}
          </AlertMessage>

          <div class="flex flex-wrap gap-2 pt-1">
            <!-- Responder sólo cuando el mensaje ya está traído: la respuesta
                 necesita el identificador del original y la cita del texto, y las
                 dos cosas vienen con el cuerpo. Un botón que a veces arma una
                 respuesta a medias es peor que un botón que aparece un segundo
                 después. -->
            <ActionButton
              v-if="cuerpo"
              :label="t('redactar.responder')"
              size="sm"
              @click="emit('responder')" />
            <ActionButton
              v-if="abierto.sin_leer"
              :label="t('mensaje.marcarLeido')"
              variant="secondary"
              size="sm"
              @click="emit('marcarLeido', abierto)" />
            <ActionButton
              :label="t('mensaje.archivar')"
              variant="secondary"
              size="sm"
              @click="emit('archive')" />
            <ActionButton
              :label="t('mensaje.borrar')"
              variant="secondary"
              size="sm"
              @click="emit('delete')" />
            <MomentPicker
              :label="t('posponer.boton')"
              :titulo="t('posponer.titulo')"
              :confirmar="t('posponer.confirmar')"
              size="sm"
              @elegir="emit('posponer', $event)" />
          </div>
        </header>

        <LoadingState v-if="cargando" size="sm" :label="t('lista.cargando')" />

        <template v-else-if="cuerpo">
          <!-- Cifrado y sin poder abrirlo: el cuerpo **no se dibuja**, aunque el
               servicio haya guardado algo. Ver `tools/smime.ts`. -->
          <AlertMessage
            v-if="smime.encryption === 'unavailable'"
            tone="warning"
            icon="channel-insecure-symbolic"
            :title="t('smime.noSePudoAbrir')"
            class="mx-4 mt-3">
            {{ t('smime.noSePudoAbrirPorQue') }}
          </AlertMessage>
          <AlertMessage
            v-else-if="pgp.encryption === 'unavailable'"
            tone="warning"
            icon="channel-insecure-symbolic"
            :title="t('pgp.noSePudoAbrir')"
            class="mx-4 mt-3">
            {{ t('pgp.noSePudoAbrirPorQue') }}
          </AlertMessage>
          <!-- Lo mismo, sin alarma: la lectura en vivo no descifra, y que todavía
               no se vea no quiere decir que no se vaya a poder. -->
          <AlertMessage
            v-else-if="smime.encryption === 'pending'"
            tone="info"
            icon="channel-secure-symbolic"
            class="mx-4 mt-3">
            {{ t('smime.cuerpoNoDisponible') }}
          </AlertMessage>

          <!-- Los dos avisos existen porque callarlos hace perder cosas: un texto
               que termina a la mitad parece un mensaje roto, y un adjunto que no
               se nombra es un archivo que la persona no sabe que recibió. -->
          <!-- Con nombre y tipo, que es lo que faltaba. Todavía no se pueden
               abrir, y el aviso lo dice: enterarse de que vino un archivo y no
               saber cuál sigue siendo perder el archivo, sólo que más despacio.

               El nombre viene saneado del sincronizador. Se muestra en un `<li>`
               y no en un enlace ni en nada que lo interprete: lo eligió quien
               mandó el mensaje. -->
          <AlertMessage
            v-if="attachments.length > 0"
            tone="info"
            icon="mail-attachment-symbolic"
            class="mx-4 mt-3">
            <p>{{ t('mensaje.adjuntos') }}</p>
            <ul class="mt-1 flex flex-col">
              <li v-for="a in attachments" :key="a.parte">
                <ListRow class="-mx-3 px-3 py-1">
                  <template #default>
                    <span class="truncate text-body-s" :title="a.tipo">{{ a.nombre }}</span>
                  </template>
                  <template #trailing>
                    <ActionButton
                      :label="guardando.has(a.parte) ? t('mensaje.guardando') : t('mensaje.guardar')"
                      variant="secondary"
                      size="sm"
                      :loading="guardando.has(a.parte)"
                      @click="guardar(a)" />
                  </template>
                </ListRow>
              </li>
            </ul>
            <p v-if="avisoGuardar" class="mt-1 text-tx-muted" role="status">{{ avisoGuardar }}</p>
          </AlertMessage>

          <!-- El mensaje con su formato, **adentro de un contenedor cerrado**.
               El servicio ya lo saneó; esto es la otra mitad, y ninguna reemplaza
               a la otra. `sandbox` vacío es el máximo de restricciones: sin
               permiso para ejecutar nada, sin identidad propia, sin formularios y
               sin poder navegar la ventana que lo contiene. Aunque un `<script>`
               se hubiera escapado del saneado, acá no corre.

               El documento que va adentro trae además su propia política, que no
               deja cargar nada. Ver `tools/formato.ts`. -->
          <template v-if="bodyHidden"></template>
          <template v-else-if="conFormato && formato">
            <!-- El botón existe porque la decisión es de la persona y no de quien
                 escribió el correo. Se va en cuanto se aprieta: lo que queda es lo
                 que no se pudo traer, si hubo algo.

                 `role="status"` lo pone el aviso del sistema por el tono. -->
            <AlertMessage
              v-if="formato.imagenes_bloqueadas > 0 && imagenes.size === 0"
              tone="info"
              icon="image-missing-symbolic"
              class="mx-4 mt-3">
              {{ blockedImages(formato.imagenes_bloqueadas) }}
              <template #actions>
                <ActionButton
                  :label="trayendo ? t('mensaje.trayendoImagenes') : t('mensaje.mostrarImagenes')"
                  variant="secondary"
                  size="sm"
                  :disabled="trayendo"
                  @click="mostrarLasImagenes()" />
              </template>
            </AlertMessage>
            <AlertMessage
              v-else-if="falloAlTraer > 0"
              tone="warning"
              icon="dialog-warning-symbolic"
              class="mx-4 mt-3">
              {{ interpolar(t('mensaje.imagenesQueFallaron'), falloAlTraer) }}
            </AlertMessage>
            <!-- Enlaces que muestran un sitio y apuntan a otro, o que usan
                 caracteres que imitan a otro. El cuerpo se dibuja sellado y los
                 enlaces no navegan, pero el aviso vale para quien copie el
                 enlace o confíe en lo que el texto dice. Ver `tools/enlaces.ts`. -->
            <AlertMessage
              v-if="enlaces.length > 0"
              tone="warning"
              icon="dialog-warning-symbolic"
              class="mx-4 mt-3">
              <p>{{ t('enlaces.aviso') }}</p>
              <ul class="mt-1 flex flex-col gap-1">
                <li v-for="(e, i) in enlaces" :key="i" class="break-all text-body-xs">
                  <span>{{ e.texto || t('enlaces.sinTexto') }}</span>
                  <span class="text-tx-muted"> → {{ e.host }}</span>
                </li>
              </ul>
            </AlertMessage>
            <iframe
              :srcdoc="documento"
              sandbox=""
              referrerpolicy="no-referrer"
              class="min-h-0 w-full flex-1 border-0"
              :title="t('mensaje.cuerpo')"></iframe>
          </template>

          <!-- `white-space: pre-wrap` y no HTML.
               El texto lo escribió cualquiera que sepa la dirección de la persona:
               se muestra, no se interpreta. Vue escapa el contenido de una
               interpolación, así que nada de acá se convierte en marcado ni carga
               una imagen remota — que es lo que le confirmaría al remitente que se
               leyó, y desde qué dirección IP. -->
          <pre
            v-else
            class="min-w-0 flex-1 whitespace-pre-wrap break-words p-4 font-sans text-body-m">{{ cuerpo.texto }}</pre>

          <AlertMessage v-if="cuerpo.recortado" tone="info" icon="dialog-information-symbolic" class="mx-4 mb-3">
            {{ t('mensaje.recortado') }}
          </AlertMessage>

          <!-- Poder volver al texto pelado es parte de la función, no un resto de
               la versión anterior: es la vista que sirve cuando un mensaje se ve
               raro o cuando no se le tiene confianza a quien lo mandó. -->
          <div class="flex items-center gap-2 px-4 pb-4">
            <ActionButton
              v-if="formato && !bodyHidden"
              :label="conFormato ? t('mensaje.verTextoPelado') : t('mensaje.verConFormato')"
              variant="secondary"
              size="sm"
              @click="conFormato = !conFormato" />
            <span v-if="!formato && !bodyHidden" class="text-body-xs text-tx-muted">{{ t('mensaje.soloTexto') }}</span>
          </div>
        </template>
      </div>
    </RevealTransition>
  </Panel>
</template>
