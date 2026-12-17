// Never interpolate backend exceptions or user input into storage diagnostics.
export function storageMessage(kind: unknown, ru: boolean) {
  switch (kind) {
    case "cleanup":
      return ru ? "Часть временных файлов не удалена. Проверьте права доступа." : "Some temporary files remain. Check permissions.";
    case "roles":
      return ru ? "Не удалось прочитать roles.json. Проверьте формат и права доступа." : "Cannot read roles.json. Check the format and permissions.";
    case "proxies":
      return ru ? "Не удалось прочитать proxies.json. Проверьте формат и права доступа." : "Cannot read proxies.json. Check the format and permissions.";
    case "invalid_proxy_file":
      return ru ? "Список сохранён без изменений. Проверьте формат строк и наличие записей в TXT." : "List unchanged. Check the TXT format and make sure it contains entries.";
    case "settings":
    case "history":
      return ru ? "Ошибка чтения. Проверьте данные и резервную копию." : "Read failed. Check the data and backup.";
    default:
      return ru ? "Ошибка записи на диск. Проверьте свободное место и права доступа." : "Write failed. Check free space and permissions.";
  }
}
