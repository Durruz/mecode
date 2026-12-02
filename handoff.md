handoff by CEO

Этот файл сохраняет исторические заметки. Актуальное состояние Windows-релиза и результаты проверок находятся в [docs/HANDOFF.md](docs/HANDOFF.md).

1. Search by history:
   - Implemented GET /api/search/messages endpoint
   - Implemented search_messages method in Hub
   - Implemented UI for searching messages in sidebar
   - Transition to specific message from search results
   - Build and tests passed (22 core tests, 10 desktop tests, 3 server tests)

2. Browser notifications:
   - Implemented permission button, service worker, and notification on response when background tab is open
   - Build and tests passed
   - Delivery when chat is closed not yet implemented

3. Project registration:
   - Connected projects.rs module in main.rs
   - Updated settings UI to use projects_list API
   - Build and tests passed (now 11 desktop tests)
