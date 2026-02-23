import { invoke } from '@tauri-apps/api/core';

const toMessage = (err, fallback) =>
  typeof err === 'string' ? err : err?.message || fallback;

export const loadSessionSummaries = async () => {
  try {
    const payload = await invoke('load_session_summaries');
    return {
      rootPath: typeof payload?.rootPath === 'string' ? payload.rootPath : '',
      sessions: Array.isArray(payload?.sessions) ? payload.sessions : [],
    };
  } catch (err) {
    throw new Error(toMessage(err, 'Failed to load session summaries.'));
  }
};

export const loadTrashSessionSummaries = async () => {
  try {
    const payload = await invoke('load_trash_session_summaries');
    return {
      rootPath: typeof payload?.rootPath === 'string' ? payload.rootPath : '',
      sessions: Array.isArray(payload?.sessions) ? payload.sessions : [],
    };
  } catch (err) {
    throw new Error(toMessage(err, 'Failed to load trash session summaries.'));
  }
};

export const loadSessionMessages = async (relPath) => {
  try {
    const payload = await invoke('load_session_messages', { relPath });
    return Array.isArray(payload?.messages) ? payload.messages : [];
  } catch (err) {
    throw new Error(toMessage(err, 'Failed to load session messages.'));
  }
};

export const runSessionAction = async ({
  action,
  cwd = '',
  sessionId = '',
  relPath = '',
  trashRelPath = '',
}) => {
  try {
    return await invoke('run_session_action', {
      request: {
        action,
        cwd,
        sessionId,
        relPath,
        trashRelPath,
      },
    });
  } catch (err) {
    throw new Error(toMessage(err, 'Failed to run session action.'));
  }
};
