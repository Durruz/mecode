// Страница из текста, без сценки: нужны только язык и общие детали
class Component extends DCLogic {
  el = {};
  r = MC.refs(this, ['box']);
  componentDidMount() { this.off = MC.join(this); }
  componentWillUnmount() { this.off(); }
  renderVals() { return MC.base(this); }
}
