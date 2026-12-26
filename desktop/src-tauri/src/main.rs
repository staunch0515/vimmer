// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tauri::Manager;

mod ai_link;
mod ai_service;
mod align;
mod api_key;
mod assets;
mod assistant;
mod beats;
mod cut_media;
mod drama;
mod drama_material;
mod drama_back;
mod drama_merge;
mod drama_series;
mod generate;
mod media;
mod music;
mod narration;
mod paid_voices;
mod paths;
mod prefs;
mod project;
mod project_assets;
mod recipes;
mod recording;
mod render;
mod renders;
mod resolve;
mod photo_library;
mod platform;
mod runtime;
mod studio;
mod synth;
mod template_ai;
mod history;
mod scene_templates;
mod stock;
mod templates;
mod my_templates;
mod my_scenes;
mod understanding;
mod video_import;

fn main() {
    // Started by an AI app: the bridge to the running Vimmer, no window.
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        return ai_link::bridge();
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(render::RenderState::default())
        .manage(resolve::ResolveState::default())
        .manage(synth::Synth::default())
        .manage(generate::GenerateState::default())
        .manage(cut_media::CutState::default())
        .manage(recipes::RecipeState::default())
        .manage(drama::DramaState::default())
        .manage(ai_link::LinkState::default())
        .manage(template_ai::FillState::default())
        .manage(video_import::ImportState::default())
        .setup(|app| {
            // 偏好设置 first: everything below may read a tool path.
            if let Ok(dir) = app.path().app_config_dir() {
                prefs::init(dir.join(prefs::FILE_NAME));
            }
            // An installed app's own files (templates, renderer, Node); none from the source tree.
            if let Ok(data) = app.path().app_data_dir() {
                if let Err(e) = runtime::init(app.path().resource_dir().ok().as_deref(), &data) {
                    eprintln!("vimmer: {e}");
                }
            }
            // Before any helper is started: they inherit it.
            ai_service::keep_sent_texts(app.handle());
            assets::allow_public_dir(app);
            media::setup(app);
            understanding::setup(app);
            studio::allow_root(app.handle());
            if let Err(e) = ai_link::listen(app.handle()) {
                eprintln!("vimmer: AI apps cannot connect: {e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            project::read_project_file,
            project::write_project_file,
            project::expand_timeline,
            resolve::resolve_timeline,
            synth::background_narration,
            synth::set_background_narration,
            prefs::get_preferences,
            prefs::set_preferences,
            prefs::preferences_status,
            prefs::endpoint_report,
            prefs::endpoint_check,
            ai_link::ai_link_pending,
            ai_link::ai_link_state,
            ai_link::ai_link_connect,
            ai_service::ai_key_state,
            ai_service::ai_set_key,
            ai_service::ai_test,
            ai_service::ai_models,
            beats::detect_beats,
            music::music_library,
            music::music_pick,
            music::music_library_add,
            narration::listen_narration,
            recording::save_recording,
            align::align_scenes,
            render::start_render,
            render::cancel_render,
            render::render_cache_info,
            render::clear_render_cache,
            render::set_render_cache_max,
            render::render_defaults,
            render::check_before_render,
            render::reveal_in_finder,
            assets::import_asset,
            assets::asset_root,
            assets::clip_audio,
            assistant::propose_edit,
            cut_media::cut_from_media_estimate,
            cut_media::cut_from_media_start,
            cut_media::cut_from_media_cancel,
            ai_service::reveal_sent_texts,
            drama::drama_key_state,
            drama::drama_set_key,
            drama::drama_write_estimate,
            drama::drama_write,
            drama::drama_new,
            drama::drama_view,
            drama::drama_save,
            drama::drama_change,
            drama::drama_advise,
            drama::drama_tip,
            drama_material::drama_material_look,
            drama_material::drama_styles,
            drama_material::drama_style_save,
            drama_material::drama_style_remove,
            drama_series::drama_series,
            drama_series::drama_series_keep,
            drama_series::drama_series_remove,
            drama_series::drama_versions,
            drama_series::drama_version,
            drama_series::drama_rows,
            drama_series::drama_rows_make,
            drama::drama_undo,
            drama::drama_back,
            drama::drama_back_take,
            drama::drama_check,
            drama::drama_ai_estimate,
            drama::drama_run,
            drama::drama_cancel,
            drama::drama_build,
            recipes::list_recipes,
            recipes::import_recipe,
            recipes::recipe_read_start,
            recipes::recipe_estimate,
            recipes::recipe_make_start,
            recipes::recipe_cancel,
            video_import::video_import_start,
            video_import::video_import_cancel,
            video_import::video_import_remap,
            video_import::video_import_model_preview,
            video_import::video_import_model_map,
            video_import::video_import_create,
            video_import::video_import_close,
            template_ai::template_fill_estimate,
            template_ai::template_fill,
            template_ai::template_fill_cancel,
            studio::studio_settings,
            studio::set_projects_root,
            studio::list_projects,
            studio::create_project,
            templates::list_templates,
            my_templates::propose_template,
            my_templates::save_as_template,
            my_templates::my_template_problems,
            my_templates::rename_my_template,
            my_templates::trash_my_template,
            my_templates::reveal_my_templates,
            history::project_history,
            history::read_version,
            scene_templates::scene_library,
            scene_templates::fill_scene_template,
            my_scenes::propose_scene_save,
            my_scenes::save_scene_to_library,
            my_scenes::rename_my_scene,
            my_scenes::trash_my_scene,
            my_scenes::reveal_my_scenes,
            photo_library::photo_library,
            photo_library::photo_library_add,
            stock::stock_status,
            stock::stock_search,
            stock::stock_import,
            stock::stock_open,
            paid_voices::paid_voices,
            paid_voices::paid_narration_estimate,
            templates::create_from_template,
            studio::open_project,
            studio::open_project_folder,
            studio::save_project,
            studio::rename_project,
            studio::duplicate_project,
            studio::trash_project,
            studio::import_timeline,
            studio::export_timeline,
            studio::reveal_path,
            project_assets::list_assets,
            project_assets::import_assets,
            project_assets::rename_asset,
            project_assets::replace_asset,
            project_assets::asset_ids,
            project_assets::cancel_import,
            project_assets::trash_asset,
            project_assets::trash_unused_assets,
            media::media_manifest,
            media::media_derived,
            media::media_cache_size,
            media::media_cache_prune,
            understanding::understanding_estimate,
            understanding::understanding_start,
            understanding::understanding_cancel,
            understanding::transcribe_assets,
            renders::list_renders,
            renders::trash_render,
            renders::add_existing_render,
            generate::generate_estimate,
            generate::start_generate,
            generate::cancel_generate
        ])
        .build(tauri::generate_context!())
        .expect("error while running Vimmer Studio")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                media::shutdown(app);
                understanding::shutdown(app);
            }
        });
}
