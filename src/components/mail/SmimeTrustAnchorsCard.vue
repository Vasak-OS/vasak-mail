<script lang="ts" setup>
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useI18n } from '@vasakgroup/tauri-plugin-i18n';
import { ActionButton, AlertMessage } from '@vasakgroup/vue-libvasak';
import { computed, ref } from 'vue';
import { type AnchorView, useAnclas } from '@/composables/use-anclas';
import type { Cuenta } from '@/composables/use-correo';
import { interpolar } from '@/tools/interpolar';

/**
 * Las anclas de confianza S/MIME de **una** cuenta: la lista curada que trae la
 * aplicación, con el estado de cada una, más las que importó la persona. Confiar
 * o desconfiar una ancla es lo que decide qué firmas puede llamar «válidas» el
 * motor de validación (en `vasak-accounts`); por eso pide el permiso del correo.
 */
const props = defineProps<{ cuenta: Cuenta }>();

const { t, locale } = useI18n();
const {
	anchors,
	busy,
	error,
	loaded,
	permissionDenied,
	noticeKey,
	trust,
	distrust,
	importFile,
	reaskPermission,
	retry,
} = useAnclas(() => props.cuenta.account_id);
const pickError = ref('');

/** El vencimiento dicho como se lee, y si ya pasó. Si no es fecha, va tal cual. */
function expiry(raw: string): { text: string; expired: boolean } {
	if (!raw) return { text: '', expired: false };
	const date = new Date(raw);
	if (Number.isNaN(date.getTime())) return { text: raw, expired: false };
	return {
		text: new Intl.DateTimeFormat(locale.value, { dateStyle: 'medium' }).format(date),
		expired: date.getTime() < Date.now(),
	};
}

/** El nombre que se muestra de un ancla: su nombre legible, o el dueño, o la huella. */
function title(anchor: AnchorView): string {
	return anchor.display_name || anchor.owner || anchor.fingerprint;
}

const noticeText = computed(() => (noticeKey.value ? t(noticeKey.value) : ''));

async function pickFile() {
	pickError.value = '';
	try {
		const chosen = await openDialog({
			multiple: false,
			title: t('anclas.elegirTitulo'),
			filters: [{ name: t('anclas.filtro'), extensions: ['pem', 'crt', 'cer', 'der'] }],
		});
		if (typeof chosen === 'string') await importFile(chosen);
	} catch (e) {
		pickError.value = String(e);
	}
}
</script>

<template>
  <div class="flex min-w-0 flex-col gap-2 rounded-corner-m border border-ui-line-weak bg-ui-surface/70 p-3">
    <h4 class="truncate font-semibold text-label-s">{{ cuenta.display_name }}</h4>

    <ul v-if="anchors.length" class="flex flex-col gap-2">
      <li
        v-for="anchor in anchors"
        :key="anchor.fingerprint"
        class="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
        <div class="min-w-0 flex-1">
          <p class="min-w-0 break-words text-body-s">
            <span class="font-semibold">{{ title(anchor) }}</span>
            <span v-if="!anchor.from_catalog" class="text-tx-muted"> · {{ t('anclas.propia') }}</span>
          </p>
          <p v-if="expiry(anchor.not_after).text" class="text-body-xs text-tx-muted">
            <span v-if="expiry(anchor.not_after).expired">{{ interpolar(t('anclas.vencida'), expiry(anchor.not_after).text) }}</span>
            <span v-else>{{ interpolar(t('anclas.vence'), expiry(anchor.not_after).text) }}</span>
          </p>
        </div>
        <ActionButton
          v-if="anchor.trusted"
          :label="t('anclas.desconfiar')"
          variant="danger"
          size="sm"
          icon="edit-delete-symbolic"
          icon-type="symbol"
          :disabled="busy"
          @click="distrust(anchor.fingerprint)" />
        <ActionButton
          v-else
          :label="t('anclas.confiar')"
          variant="primary"
          size="sm"
          icon="emblem-ok-symbolic"
          icon-type="symbol"
          :disabled="busy"
          @click="trust(anchor.fingerprint)" />
      </li>
    </ul>

    <!-- «Vacía» sólo tras una lectura exitosa: nunca sobre una que falló. -->
    <p v-else-if="loaded" class="text-body-xs text-tx-muted">{{ t('anclas.vacia') }}</p>

    <!-- Importar la raíz de la propia organización, para firmas internas. -->
    <ActionButton
      :label="t('anclas.importar')"
      variant="secondary"
      size="sm"
      icon="application-certificate-symbolic"
      icon-type="symbol"
      :disabled="busy"
      class="self-start"
      @click="pickFile" />

    <!-- El «no» del almacén: se ofrece volver a pedir el permiso, como en la lista. -->
    <AlertMessage v-if="permissionDenied" tone="warning" icon="dialog-warning">
      <div class="flex flex-col gap-2">
        <span>{{ t('anclas.sinPermiso') }}</span>
        <ActionButton
          :label="t('permiso.pedir')"
          variant="secondary"
          size="sm"
          :disabled="busy"
          class="self-start"
          @click="reaskPermission" />
      </div>
    </AlertMessage>

    <AlertMessage v-if="noticeText" tone="info" icon="dialog-information">
      <span class="break-words">{{ noticeText }}</span>
    </AlertMessage>

    <!-- Un error de lectura: se ofrece releer (nunca repite una mutación). -->
    <AlertMessage v-if="error" tone="error" icon="dialog-error">
      <div class="flex flex-col gap-2">
        <span class="break-words">{{ error }}</span>
        <ActionButton
          :label="t('anclas.reintentar')"
          variant="secondary"
          size="sm"
          :disabled="busy"
          class="self-start"
          @click="retry" />
      </div>
    </AlertMessage>
    <AlertMessage v-if="pickError" tone="error" icon="dialog-error">
      <span class="break-words">{{ pickError }}</span>
    </AlertMessage>
  </div>
</template>
