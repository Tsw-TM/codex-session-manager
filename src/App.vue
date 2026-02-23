<script setup>
import { computed, ref } from 'vue';
import ChatDialog from './components/ChatDialog.vue';
import SessionCard from './components/SessionCard.vue';
import SessionHeader from './components/SessionHeader.vue';
import {
  loadSessionMessages,
  loadSessionSummaries,
  loadTrashSessionSummaries,
  runSessionAction,
} from './utils/sessionApi';
import { NO_REQUEST_TEXT, formatDate, formatDuration } from './utils/sessionParsing';
import { projectTone } from './utils/projectTone';

const sessionItems = ref([]);
const trashItems = ref([]);
const sessionsRootPath = ref('');

const showEmpty = ref(false);

const sessions = computed(() => {
  let list = sessionItems.value;
  if (!showEmpty.value) {
    list = list.filter((session) => session.firstRequest !== NO_REQUEST_TEXT);
  }
  return list;
});

const sessionsList = computed(() => {
  const unique = new Map();
  sessions.value.forEach((s) => {
    const key = s.sessionId || s.id;
    const current = unique.get(key);
    if (!current) {
      unique.set(key, s);
      return;
    }
    const currentTime = new Date(current.createdAt || 0).getTime();
    const newTime = new Date(s.createdAt || 0).getTime();
    if (newTime > currentTime) {
      unique.set(key, s);
    }
  });
  return Array.from(unique.values());
});

const groupBy = ref('project');

const groupOptions = [
  { title: 'By project', value: 'project' },
  { title: 'By date', value: 'date' },
  { title: 'No grouping', value: 'none' },
];

const formatDay = (value) => {
  if (!value) return 'Unknown date';
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return 'Unknown date';
  return new Intl.DateTimeFormat(undefined, {
    day: '2-digit',
    month: 'short',
    year: 'numeric',
  }).format(date);
};

const groupedSessions = computed(() => {
  const list = sessionsList.value;
  if (groupBy.value === 'none') {
    return [{ label: null, items: list }];
  }

  const map = new Map();
  list.forEach((session) => {
    const key =
      groupBy.value === 'project'
        ? session.projectName || 'Unknown project'
        : formatDay(session.createdAt);
    if (!map.has(key)) map.set(key, []);
    map.get(key).push(session);
  });

  let sorted;
  if (groupBy.value === 'date') {
    sorted = Array.from(map.entries()).sort((a, b) =>
      new Date(b[0]).getTime() - new Date(a[0]).getTime(),
    );
  } else {
    sorted = Array.from(map.entries()).sort((a, b) =>
      String(a[0]).localeCompare(String(b[0])),
    );
  }

  return sorted.map(([label, items]) => {
    const totalActiveMs = items.reduce((sum, session) => sum + (session.activeMs || 0), 0);
    const totalUserCommands = items.reduce(
      (sum, session) => sum + (session.userCommandCount || 0),
      0,
    );
    return {
      label,
      items,
      summary: {
        active: formatDuration(totalActiveMs),
        userCommands: totalUserCommands,
      },
    };
  });
});

const dialogSession = ref(null);
const dialogOpen = ref(false);
const dialogLoading = ref(false);
const trashDialogOpen = ref(false);
const pendingUndo = ref(null);

const toastOpen = ref(false);
const toastText = ref('');
const toastColor = ref('info');
const toastTimeout = ref(2600);
const toastActionLabel = ref('');
const toastActionHandler = ref(null);

const trashSessions = computed(() => trashItems.value);

const trashCount = computed(() => trashSessions.value.length);

const refreshSessions = async () => {
  try {
    const [summaryPayload, trashSummaryPayload] = await Promise.all([
      loadSessionSummaries(),
      loadTrashSessionSummaries(),
    ]);
    sessionItems.value = summaryPayload.sessions || [];
    trashItems.value = (trashSummaryPayload.sessions || []).sort(
      (a, b) => new Date(b.trashedAt || 0).getTime() - new Date(a.trashedAt || 0).getTime(),
    );
    sessionsRootPath.value = summaryPayload.rootPath || trashSummaryPayload.rootPath || '';
  } catch (err) {
    console.warn('Failed to refresh sessions', err);
    sessionItems.value = [];
    trashItems.value = [];
    sessionsRootPath.value = '';
  }
};

refreshSessions();

const showToast = (text, color = 'info', options = {}) => {
  toastText.value = text;
  toastColor.value = color;
  toastTimeout.value = options.timeout ?? 2600;
  toastActionLabel.value = options.actionLabel || '';
  toastActionHandler.value = typeof options.onAction === 'function' ? options.onAction : null;
  toastOpen.value = false;
  requestAnimationFrame(() => {
    toastOpen.value = true;
  });
};

const onToastAction = async () => {
  const handler = toastActionHandler.value;
  toastOpen.value = false;
  toastActionLabel.value = '';
  toastActionHandler.value = null;
  if (typeof handler === 'function') {
    await handler();
  }
};

const openSession = async (session) => {
  dialogSession.value = session;
  dialogOpen.value = true;

  const hasMessages = Array.isArray(session?.messages) && session.messages.length > 0;
  if (hasMessages) {
    return;
  }

  dialogLoading.value = true;
  try {
    const messages = await loadSessionMessages(session.id);
    session.messages = messages;
    if (dialogSession.value?.id === session.id) {
      dialogSession.value = {
        ...session,
        messages,
      };
    }
  } catch (err) {
    console.warn('Failed to load session details', err);
    showToast(err?.message || 'Failed to load session details.', 'error');
  } finally {
    dialogLoading.value = false;
  }
};

const openTrash = () => {
  trashDialogOpen.value = true;
};

const closeSession = () => {
  dialogOpen.value = false;
  dialogLoading.value = false;
  dialogSession.value = null;
};

const copyResume = async (session) => {
  try {
    await runSessionAction({
      action: 'resume',
      cwd: session.cwd,
      sessionId: session.sessionId,
    });
    showToast('Resume command launched in a new terminal.', 'success');
  } catch (err) {
    console.warn('Failed to launch resume', err);
    showToast(err?.message || 'Failed to launch resume command.', 'error');
  }
};

const copyNewSession = async (session) => {
  try {
    await runSessionAction({
      action: 'new-session',
      cwd: session.cwd,
    });
    showToast('New Codex session command launched in a new terminal.', 'success');
  } catch (err) {
    console.warn('Failed to launch new session', err);
    showToast(err?.message || 'Failed to launch new session command.', 'error');
  }
};

const restoreTrash = async (trashRelPath, silent = false) => {
  await runSessionAction({
    action: 'restore',
    trashRelPath,
  });
  if (pendingUndo.value?.trashRelPath === trashRelPath) {
    pendingUndo.value = null;
  }
  await refreshSessions();
  if (!silent) {
    showToast('Session restored from trash.', 'success');
  }
};

const undoLastRemove = async () => {
  const last = pendingUndo.value;
  if (!last?.trashRelPath) {
    showToast('Nothing to undo.', 'info');
    return;
  }

  try {
    await restoreTrash(last.trashRelPath, true);
    showToast('Undo complete. Session restored.', 'success');
  } catch (err) {
    console.warn('Failed to undo trash move', err);
    showToast(err?.message || 'Failed to undo removal.', 'error');
  }
};

const copyRemove = async (session) => {
  const relPath = String(session?.id || '').trim();
  if (!relPath) {
    showToast('Session path is missing.', 'error');
    return;
  }

  const confirmed = window.confirm(`Move this session to trash?\n\n${relPath}`);
  if (!confirmed) return;

  try {
    const result = await runSessionAction({
      action: 'remove',
      relPath,
    });
    pendingUndo.value = result?.trashRelPath
      ? {
          trashRelPath: result.trashRelPath,
          originalRelPath: result.originalRelPath || relPath,
        }
      : null;
    await refreshSessions();
    showToast('Session moved to trash.', 'warning', {
      actionLabel: 'Undo',
      onAction: undoLastRemove,
      timeout: 7000,
    });
  } catch (err) {
    console.warn('Failed to move session to trash', err);
    showToast(err?.message || 'Failed to move session to trash.', 'error');
  }
};

const restoreTrashItem = async (session) => {
  try {
    await restoreTrash(session.trashRelPath);
  } catch (err) {
    console.warn('Failed to restore trash session', err);
    showToast(err?.message || 'Failed to restore session.', 'error');
  }
};

const purgeTrashItem = async (session) => {
  const target = session?.originalRelPath || session?.trashRelPath || '';
  const confirmed = window.confirm(`Permanently delete this trashed session?\n\n${target}`);
  if (!confirmed) return;

  try {
    await runSessionAction({
      action: 'purge-trash',
      trashRelPath: session.trashRelPath,
    });
    if (pendingUndo.value?.trashRelPath === session.trashRelPath) {
      pendingUndo.value = null;
    }
    await refreshSessions();
    showToast('Trashed session permanently deleted.', 'success');
  } catch (err) {
    console.warn('Failed to permanently delete trash session', err);
    showToast(err?.message || 'Failed to permanently delete trash session.', 'error');
  }
};
</script>

<template>
  <v-app>
    <v-main>
      <v-container fluid class="pt-0 pb-6 px-0">
        <SessionHeader
          v-model:group-by="groupBy"
          v-model:show-empty="showEmpty"
          :group-options="groupOptions"
          :sessions-count="sessions.length"
          :trash-count="trashCount"
          :sessions-root-path="sessionsRootPath"
          @refresh="refreshSessions"
          @open-trash="openTrash"
        />

        <div class="page-pad">
          <div v-for="group in groupedSessions" :key="group.label || 'all'" class="mb-6">
            <div v-if="group.label" class="d-flex align-center mb-2">
              <div class="text-subtitle-1 font-weight-semibold text-medium-emphasis mr-2">
                {{ group.label }}
              </div>
              <div class="text-body-2 text-medium-emphasis mr-3">
                {{ group.summary.userCommands }} user cmds • {{ group.summary.active }} active
              </div>
              <v-spacer />
              <v-btn
                v-if="groupBy === 'project'"
                color="primary"
                variant="text"
                size="small"
                title="Run now"
                @click="copyNewSession(group.items[0])"
              >
                <v-icon size="16" class="mr-1" icon="mdi-plus-circle-outline"></v-icon>
                New session
              </v-btn>
            </div>
            <v-row dense>
              <v-col
                v-for="session in group.items"
                :key="session.id"
                cols="12"
                md="6"
                lg="4"
              >
                <SessionCard
                  :session="session"
                  :tone="projectTone(session.projectName)"
                  :format-date="formatDate"
                  @copy-resume="copyResume"
                  @copy-remove="copyRemove"
                  @open="openSession"
                />
              </v-col>
            </v-row>
          </div>

          <v-alert
            v-if="!sessions.length"
            type="info"
            variant="tonal"
            class="mt-4"
          >
            No session files found.
          </v-alert>
        </div>
      </v-container>

      <ChatDialog
        v-model="dialogOpen"
        :session="dialogSession"
        :loading="dialogLoading"
        :format-date="formatDate"
        @copy-resume="copyResume"
        @close="closeSession"
      />

      <v-dialog
        v-model="trashDialogOpen"
        max-width="980"
        scrollable
      >
        <v-card>
          <v-card-title class="d-flex align-center">
            <span class="text-h6">Session Trash</span>
            <v-spacer />
            <v-chip color="grey-darken-2" variant="flat">
              {{ trashCount }} items
            </v-chip>
          </v-card-title>

          <v-card-text class="trash-scroll">
            <v-alert
              v-if="!trashSessions.length"
              type="info"
              variant="tonal"
            >
              Trash is empty.
            </v-alert>

            <v-list
              v-else
              lines="three"
              class="trash-list"
            >
              <v-list-item
                v-for="trash in trashSessions"
                :key="trash.trashRelPath"
                class="trash-item"
              >
                <v-list-item-title class="font-weight-medium">
                  {{ trash.projectName }}
                </v-list-item-title>
                <v-list-item-subtitle>
                  <div class="text-caption text-medium-emphasis">
                    Original: {{ trash.originalRelPath }}
                  </div>
                  <div class="text-caption text-medium-emphasis mb-1">
                    Trashed: {{ formatDate(trash.trashedAt) }}
                  </div>
                  <div class="text-body-2 trash-request">
                    {{ trash.firstRequest }}
                  </div>
                </v-list-item-subtitle>
                <template #append>
                  <div class="d-flex align-center flex-wrap gap-2">
                    <v-btn
                      color="primary"
                      variant="flat"
                      size="small"
                      @click="restoreTrashItem(trash)"
                    >
                      Restore
                    </v-btn>
                    <v-btn
                      color="red"
                      variant="flat"
                      size="small"
                      @click="purgeTrashItem(trash)"
                    >
                      Delete Permanently
                    </v-btn>
                  </div>
                </template>
              </v-list-item>
            </v-list>
          </v-card-text>

          <v-card-actions>
            <v-spacer />
            <v-btn
              color="primary"
              variant="flat"
              @click="trashDialogOpen = false"
            >
              Close
            </v-btn>
          </v-card-actions>
        </v-card>
      </v-dialog>

      <v-snackbar
        v-model="toastOpen"
        :color="toastColor"
        :timeout="toastTimeout"
        location="bottom"
      >
        {{ toastText }}
        <template #actions>
          <v-btn
            v-if="toastActionLabel"
            variant="text"
            @click="onToastAction"
          >
            {{ toastActionLabel }}
          </v-btn>
        </template>
      </v-snackbar>
    </v-main>
  </v-app>
</template>

<style scoped>
.page-pad {
  padding: 28px 16px 0;
}

@media (min-width: 960px) {
  .page-pad {
    padding: 24px 24px 0;
  }
}

:global(.v-main) {
  padding-top: 0 !important;
}

.trash-scroll {
  max-height: 70vh;
}

.trash-list {
  background: transparent;
}

.trash-item {
  border: 1px solid rgba(0, 0, 0, 0.05);
  border-radius: 10px;
  margin-bottom: 10px;
}

.trash-request {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
</style>
