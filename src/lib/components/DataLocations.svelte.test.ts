import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, waitFor } from '@testing-library/svelte';

const ipc = vi.hoisted(() => ({
  dataLocations: vi.fn(),
  listOrphanLlmFiles: vi.fn(),
  deleteOrphanLlmFile: vi.fn(),
  pickModelsDir: vi.fn(),
  checkModelsDir: vi.fn(),
  changeModelsDir: vi.fn(),
  onModelsMoveProgress: vi.fn(() => Promise.resolve(() => {}))
}));
vi.mock('$lib/ipc', () => ipc);

import DataLocations from './DataLocations.svelte';
import { modelsDir } from '$lib/models-dir.svelte';

const info = {
  version: '0.1.0 (abc)',
  config_dir: '/c',
  data_dir: '/d',
  models_dir: '/m',
  models_dir_custom: false,
  log_dir: '/l',
  models_bytes: 2 * 1_073_741_824,
  data_bytes: 1_048_576
};

describe('<DataLocations>', () => {
  it('lists each location with its size', async () => {
    ipc.dataLocations.mockResolvedValue(info);
    ipc.listOrphanLlmFiles.mockResolvedValue([]);
    const { findByText, getByText } = render(DataLocations);
    expect(await findByText('0.1.0 (abc)')).toBeInTheDocument();
    expect(getByText('2.0 GB')).toBeInTheDocument();
    expect(getByText('1.0 MB')).toBeInTheDocument();
  });

  it('lists files left by older versions and deletes them', async () => {
    ipc.dataLocations.mockResolvedValue(info);
    ipc.listOrphanLlmFiles.mockResolvedValue([{ name: 'old-Q4.gguf', size: 1_073_741_824 }]);
    ipc.deleteOrphanLlmFile.mockResolvedValue(undefined);
    const { findByLabelText } = render(DataLocations);
    await fireEvent.click(await findByLabelText('old-Q4.gguf を削除'));
    await waitFor(() => expect(ipc.deleteOrphanLlmFile).toHaveBeenCalledWith('old-Q4.gguf'));
  });

  it('moves the models to the chosen folder', async () => {
    ipc.dataLocations.mockResolvedValue(info);
    ipc.listOrphanLlmFiles.mockResolvedValue([]);
    ipc.pickModelsDir.mockResolvedValue('/n');
    ipc.checkModelsDir.mockResolvedValue({ path: '/n', move_bytes: 1_048_576, has_models: true, problem: null, move_problem: null });
    ipc.changeModelsDir.mockResolvedValue(0);
    const { findByLabelText, findByText } = render(DataLocations);
    await fireEvent.click(await findByLabelText('保存先を変更'));
    expect(await findByText('既存モデル 1.0 MB')).toBeInTheDocument();
    await fireEvent.click(await findByText('移動'));
    await waitFor(() => expect(ipc.changeModelsDir).toHaveBeenCalledWith('/n', true));
  });

  it('switches at once when there is nothing to move', async () => {
    ipc.dataLocations.mockResolvedValue(info);
    ipc.listOrphanLlmFiles.mockResolvedValue([]);
    ipc.pickModelsDir.mockResolvedValue('/n');
    ipc.checkModelsDir.mockResolvedValue({ path: '/n', move_bytes: 0, has_models: false, problem: null, move_problem: null });
    ipc.changeModelsDir.mockResolvedValue(0);
    const { findByLabelText } = render(DataLocations);
    await fireEvent.click(await findByLabelText('保存先を変更'));
    await waitFor(() => expect(ipc.changeModelsDir).toHaveBeenCalledWith('/n', false));
  });

  it('asks the model panels to reload after a change', async () => {
    ipc.dataLocations.mockResolvedValue(info);
    ipc.listOrphanLlmFiles.mockResolvedValue([]);
    ipc.pickModelsDir.mockResolvedValue('/n');
    ipc.checkModelsDir.mockResolvedValue({ path: '/n', move_bytes: 0, has_models: false, problem: null, move_problem: null });
    ipc.changeModelsDir.mockResolvedValue(0);
    const before = modelsDir.version;
    const { findByLabelText } = render(DataLocations);
    await fireEvent.click(await findByLabelText('保存先を変更'));
    await waitFor(() => expect(modelsDir.version).toBe(before + 1));
  });

  it('offers only switching when the models cannot be moved there', async () => {
    ipc.dataLocations.mockResolvedValue({ ...info, models_dir_custom: true });
    ipc.listOrphanLlmFiles.mockResolvedValue([]);
    ipc.checkModelsDir.mockResolvedValue({ path: '/b', move_bytes: 5, has_models: true, problem: null, move_problem: '空き容量不足' });
    const { findByLabelText, findAllByText, queryByText } = render(DataLocations);
    await fireEvent.click(await findByLabelText('既定の保存先へ変更'));
    expect((await findAllByText('空き容量不足')).length).toBeGreaterThan(0);
    expect(queryByText('移動')).toBeNull();
    expect(ipc.checkModelsDir).toHaveBeenCalledWith('');
  });
});
