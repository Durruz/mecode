// Необязательный вид панели. Выполняется только после явного включения кода.
// Доступен только объект mecode: DOM Mecode, IPC и сеть недоступны.
mecode.heading("Вид из изолированного кода");
mecode.text("Этот текст нарисован в sandbox-iframe. У него нет доступа к IPC Mecode.");
mecode.button("Вставить вопрос о тестах", () => {
  mecode.action({ kind: "prompt", text: "Какие тесты стоит добавить в этот проект?" });
});
mecode.button("Выполнить объявленную команду", () => {
  mecode.action({ kind: "command", id: "greet" });
});
