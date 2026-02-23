<script setup>
import { computed } from 'vue';

const props = defineProps({
  groupBy: {
    type: String,
    required: true,
  },
  groupOptions: {
    type: Array,
    required: true,
  },
  sessionsCount: {
    type: Number,
    default: 0,
  },
  trashCount: {
    type: Number,
    default: 0,
  },
  sessionsRootPath: {
    type: String,
    default: '',
  },
  showEmpty: {
    type: Boolean,
    default: false,
  },
});

const emit = defineEmits(['update:groupBy', 'update:showEmpty', 'refresh', 'open-trash']);

const groupModel = computed({
  get: () => props.groupBy,
  set: (value) => emit('update:groupBy', value),
});

const showEmptyModel = computed({
  get: () => props.showEmpty,
  set: (value) => emit('update:showEmpty', value),
});
</script>

<template>
  <div class="header-sticky d-flex align-center justify-space-between flex-wrap px-4 px-md-6">
    <div>
      <h1 class="text-h4 font-weight-bold mb-1">Codex Sessions Manager</h1>
      <p class="text-body-2 text-medium-emphasis">
        Showcase of recorded coding agent sessions parsed from JSONL archives.
      </p>
      <p class="text-caption text-medium-emphasis session-path">
        Current sessions path:
        <span class="path-value">{{ sessionsRootPath || 'Unavailable' }}</span>
      </p>
    </div>
    <div class="d-flex align-center gap-3 flex-wrap">
      <v-btn-toggle
        v-model="groupModel"
        divided
        density="comfortable"
        class="group-toggle mr-3"
      >
        <v-btn
          v-for="option in groupOptions"
          :key="option.value"
          :value="option.value"
          variant="outlined"
        >
          {{ option.title }}
        </v-btn>
      </v-btn-toggle>
      <v-chip color="primary" variant="flat" class="text-body-2">
        {{ sessionsCount }} sessions
      </v-chip>
      <v-btn
        color="grey-darken-2"
        variant="flat"
        size="small"
        class="ml-1"
        @click="emit('open-trash')"
      >
        <v-icon size="16" class="mr-1" icon="mdi-trash-can-outline"></v-icon>
        Trash ({{ trashCount }})
      </v-btn>
      <v-checkbox
        v-model="showEmptyModel"
        density="compact"
        hide-details
        label="Show empty sessions"
        class="ml-2"
      />
      <v-btn
        color="secondary"
        variant="flat"
        size="large"
        class="refresh-btn"
        @click="emit('refresh')"
      >
        <v-icon size="18" class="mr-1" icon="mdi-refresh"></v-icon>
        Refresh
      </v-btn>
    </div>
  </div>
</template>

<style scoped>
.header-sticky {
  position: sticky;
  top: 0;
  z-index: 10;
  padding: 16px 0 22px;
  margin: 0;
  background: rgba(232, 235, 240, 0.92);
  backdrop-filter: blur(6px);
  border-bottom: 1px solid rgba(0, 0, 0, 0.04);
  box-shadow: 0 6px 16px rgba(0, 0, 0, 0.06);
}

.group-toggle {
  min-width: 260px;
}

.refresh-btn {
  margin-left: 8px;
}

.session-path {
  margin: 0;
}

.path-value {
  font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, 'Liberation Mono',
    'Courier New', monospace;
  word-break: break-all;
}
</style>
