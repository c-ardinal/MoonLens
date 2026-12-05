/**
 * モデル保存先の変更回数。変更後、保持中のモデル管理欄を再生成し、
 * 新しい保存先の取得状況を再読込。
 */
export const modelsDir = $state({ version: 0 });

export function modelsDirChanged() {
  modelsDir.version += 1;
}
