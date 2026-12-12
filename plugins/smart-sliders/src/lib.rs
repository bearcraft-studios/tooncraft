//! Smart Sliders: two independent controls for symbol-layer time.
use serde::{Deserialize, Serialize};
use tooncraft_plugin::serde_json::{self, Value, json};
use tooncraft_plugin::{Plugin, Result, call, commands, document, events, layers, ui};

const PANEL: &str = "smart-sliders";
const DATA_KEY: &str = "smart_sliders_v1";
const MAX_CLIP_FRAMES: u32 = 300;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct StableId {
    #[serde(rename = "$id")]
    id: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Marker {
    #[serde(default)]
    layer: StableId,
    #[serde(default = "one")]
    frames: u32,
    #[serde(default)]
    label: String,
}
fn one() -> u32 { 1 }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Setup {
    #[serde(default)]
    x: Marker,
    #[serde(default)]
    y: Marker,
}

#[derive(Default)]
struct SmartSliders {
    open: bool,
    setup: Setup,
}

fn load() -> Setup {
    call("document.data", &json!({"key": DATA_KEY}))
        .ok()
        .and_then(|v| v.get("value").cloned())
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}
fn save(setup: &Setup) {
    if let Ok(value) = serde_json::to_value(setup) {
        let _ = call("document.set_data", &json!({"key": DATA_KEY, "value": value}));
    }
}
fn current_frame() -> Option<u32> {
    document::info().ok().filter(|d| d.open).map(|d| d.frame.max(1))
}
fn layer_name(id: u64) -> String {
    layers::list(None, None).ok().and_then(|ls| ls.into_iter().find(|l| l.id == id).map(|l| l.name))
        .unwrap_or_else(|| "Assigned symbol".into())
}
fn percent_for(layer: u64, frames: u32, main_frame: u32) -> f32 {
    let args = json!({"layer": layer, "frame": main_frame});
    let Ok(v) = call("layers.keys", &args) else { return 0.0 };
    let start = v.get("start").and_then(Value::as_i64).unwrap_or(1);
    let local = i64::from(main_frame) - start;
    let mut value = v.get("values").and_then(|x| x.get("ti")).and_then(Value::as_f64).unwrap_or(1.0);
    if let Some(keys) = v.get("keys").and_then(Value::as_array) {
        let mut i = 0;
        while i + 1 < keys.len() {
            if keys[i].as_str() == Some("ti") {
                if let Some(vs) = keys[i + 1].get("f").and_then(Value::as_array) {
                    if let Some((n, _)) = vs.iter().enumerate().filter_map(|(n,f)| f.as_i64().map(|f|(n,f))).filter(|(_,f)| *f <= local).last() {
                        if let Some(vv) = keys[i + 1].get("v").and_then(Value::as_array).and_then(|a|a.get(n)).and_then(Value::as_f64) { value=vv; }
                    }
                }
                break;
            }
            i += 2;
        }
    }
    if frames <= 1 { 0.0 } else { ((value - 1.0) as f32 / (frames - 1) as f32 * 100.0).clamp(0.0,100.0) }
}
impl SmartSliders {
    fn assign(&mut self, axis: &str, args: &Value) {
        let id = args.get("layer").and_then(|v| v.get("$id").or(Some(v))).and_then(Value::as_u64)
            .or_else(|| args.get("id").and_then(Value::as_u64))
            .or_else(|| layers::current().ok().flatten().map(|l| l.id));
        let Some(id) = id else { let _=ui::notice("Select a symbol layer first."); return; };
        let Some(layer) = layers::list(None,None).ok().and_then(|ls|ls.into_iter().find(|l|l.id==id)) else {
            let _=ui::notice("That layer is not in the current drawing."); return;
        };
        if layer.kind != "symbol" { let _=ui::notice("Smart Sliders can only be assigned to a symbol layer."); return; }
        if (axis=="x" && self.setup.y.layer.id==id) || (axis=="y" && self.setup.x.layer.id==id) {
            let _=ui::notice("X and Y must control two different symbol layers."); return;
        }
        let marker=if axis=="x" {&mut self.setup.x} else {&mut self.setup.y};
        marker.layer=StableId{id};
        marker.label=layer.name;
        marker.frames=marker.frames.clamp(1,MAX_CLIP_FRAMES);
        save(&self.setup);
        self.show();
    }
    fn set_value(&mut self, axis: &str, percent: f32) {
        let marker=if axis=="x" {&self.setup.x} else {&self.setup.y};
        let id=marker.layer.id;
        if id==0 {let _=ui::notice("Assign a symbol layer to this slider first.");return;}
        let Some(frame)=current_frame() else {return};
        let Ok(meta)=call("layers.keys",&json!({"layer":id,"frame":frame})) else {
            let _=ui::notice("The assigned marker is unavailable at this timeline frame.");return;
        };
        let start=meta.get("start").and_then(Value::as_i64).unwrap_or(1);
        let length=meta.get("length").and_then(Value::as_i64);
        if length.is_some_and(|n| i64::from(frame) >= start+n) || i64::from(frame)<start {
            let _=ui::notice("Move the playhead onto a drawing that contains the assigned marker.");return;
        }
        let local=i64::from(frame)-start;
        let frames=marker.frames.max(1);
        let clip_frame=1.0+(percent.clamp(0.0,100.0)/100.0)*(frames.saturating_sub(1) as f32);
        let value=clip_frame.round() as i64;
        if let Err(e)=call("layers.key",&json!({"layer":id,"channel":"ti","frame":local,"value":value})) {
            let _=ui::notice(&format!("Could not key marker time: {e}"));return;
        }
        self.show();
    }
    fn show(&mut self) {
        let mut p=ui::Panel::new(PANEL,"Smart Sliders");
        if !document::info().is_ok_and(|d|d.open) {
            p=p.text("Open a project to use Smart Sliders.");
        } else {
            p=p.text("Assign two different symbol layers from their layer menus.");
            p=p.text(&format!("X Slider: {} ({} frames)", if self.setup.x.layer.id==0 {"Not assigned"} else {&self.setup.x.label},self.setup.x.frames));
            p=p.slider("x_value","X Slider",0.0,100.0,1.0,0.0,"%");
            p=p.slider("x_frames","X marker clip length",1.0,MAX_CLIP_FRAMES as f32,1.0,self.setup.x.frames as f32," frames");
            p=p.text(&format!("Y Slider: {} ({} frames)", if self.setup.y.layer.id==0 {"Not assigned"} else {&self.setup.y.label},self.setup.y.frames));
            p=p.slider("y_value","Y Slider",0.0,100.0,1.0,0.0,"%");
            p=p.slider("y_frames","Y marker clip length",1.0,MAX_CLIP_FRAMES as f32,1.0,self.setup.y.frames as f32," frames");
            p=p.button("refresh","Refresh controls at current frame");
        }
        if p.show().is_ok(){self.open=true;}
    }
}
impl Plugin for SmartSliders {
    fn start(&mut self)->Result<()> {
        commands::register("smart_sliders","Smart Sliders")?;
        commands::register("assign_x","Assign as X Marker")?;
        commands::register("assign_y","Assign as Y Marker")?;
        ui::menu_item("smart_sliders","Smart Sliders","smart_sliders",ui::Place::Menu)?;
        ui::menu_item("assign_x","Assign as X Marker","assign_x",ui::Place::Layer)?;
        ui::menu_item("assign_y","Assign as Y Marker","assign_y",ui::Place::Layer)?;
        events::subscribe(&[events::DOCUMENT_OPEN,events::FRAME_CHANGE,events::LAYER_CHANGE])?;
        self.setup=load();
        Ok(())
    }
    fn command(&mut self,name:&str,args:Value) {
        match name {
            "smart_sliders"=>{self.setup=load();self.show();}
            "assign_x"=>self.assign("x",&args),
            "assign_y"=>self.assign("y",&args),
            _=>{}
        }
    }
    fn event(&mut self,event:&str,_fields:Value) {
        if event==events::DOCUMENT_OPEN {self.setup=load();}
        if self.open {self.show();}
    }
    fn panel(&mut self,_panel:&str,key:Option<&str>,value:f64) {
        let Some(key)=key else{return};
        match key {
            "x_value"=>self.set_value("x",value as f32),
            "y_value"=>self.set_value("y",value as f32),
            "x_frames"=>{self.setup.x.frames=(value.round() as u32).clamp(1,MAX_CLIP_FRAMES);save(&self.setup);self.show();}
            "y_frames"=>{self.setup.y.frames=(value.round() as u32).clamp(1,MAX_CLIP_FRAMES);save(&self.setup);self.show();}
            "refresh"=>self.show(),
            _=>{}
        }
    }
    fn panel_closed(&mut self,_panel:&str){self.open=false;}
}
tooncraft_plugin::export!(SmartSliders);
