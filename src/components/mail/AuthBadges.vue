<script lang="ts" setup>
import { useI18n } from '@vasakgroup/tauri-plugin-i18n';
import { Chip, Popover, PopoverContent, PopoverTrigger } from '@vasakgroup/vue-libvasak';
import { ref } from 'vue';

/**
 * El distintivo de «Remitente autenticado».
 *
 * Aparece **sólo** cuando `describeAutenticacion` dio `authenticated`: la cabecera
 * `Authentication-Results` es del servidor de la cuenta —su `authserv-id` coincide
 * con el de confianza— y DMARC pasó. Esa doble condición es lo que lo hace no
 * falsificable: una cabecera que puso quien mandó el correo trae otro `authserv-id`
 * (o ninguno), no coincide, y el distintivo no se enciende. Quién decide eso:
 * `tools/autenticacion.ts` (vasak-mail#101). Acá sólo se dibuja.
 *
 * **Informativo, con la explicación a un clic** (igual que `SmimeBadges`): una
 * pastilla neutra con el icono de seguridad y, al abrirla, qué comprobó el
 * servidor y qué no. No promete que el contenido sea seguro —eso no lo sabe—:
 * sólo que el remitente es quien dice ser.
 */
const { t } = useI18n();

/** Si está abierta la explicación del distintivo. */
const explaining = ref(false);
</script>

<template>
  <!-- `flex-wrap` y `min-w-0`: en una ventana angosta la pastilla se corta con
       puntos suspensivos en vez de desbordar, como las de `SmimeBadges`. -->
  <div class="flex min-w-0 flex-wrap gap-2 pt-1">
    <Popover v-model:open="explaining">
      <PopoverTrigger as-child>
        <Chip
          interactive
          :label="t('autenticacion.autenticado')"
          icon="security-high-symbolic"
          :title="t('autenticacion.autenticado')" />
      </PopoverTrigger>
      <PopoverContent
        side="bottom"
        align="start"
        padding="sm"
        :label="t('autenticacion.autenticadoTitulo')"
        class="w-72 max-w-full">
        <p class="font-semibold text-label-s">{{ t('autenticacion.autenticadoTitulo') }}</p>
        <p class="mt-1 break-words text-body-s">{{ t('autenticacion.autenticadoPorQue') }}</p>
      </PopoverContent>
    </Popover>
  </div>
</template>
