use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Wry};

pub const TRAY_ID: &str = "pulsebar-tray";

pub fn build_context_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let open_item = MenuItem::with_id(app, "open_flyout", "Mở bảng chi tiết", true, None::<&str>)?;
    let settings_item = MenuItem::with_id(app, "open_settings", "Cài đặt", true, None::<&str>)?;
    let reanchor_item = MenuItem::with_id(app, "reanchor", "Căn lại vị trí", true, None::<&str>)?;
    let toggle_bar_item =
        MenuItem::with_id(app, "toggle_bar", "Tạm ẩn thanh", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let exit_item = MenuItem::with_id(app, "exit", "Thoát", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &open_item,
            &settings_item,
            &reanchor_item,
            &toggle_bar_item,
            &sep,
            &exit_item,
        ],
    )
}

pub fn handle_menu_action(app: &AppHandle, id: &str) {
    match id {
        "open_flyout" => crate::toggle_flyout_impl(app, Some(true)),
        "open_settings" => crate::open_flyout_settings_impl(app),
        "reanchor" => crate::reanchor_bar_impl(app),
        "toggle_bar" => crate::toggle_bar_visibility_impl(app),
        "exit" => {
            crate::flush_energy_impl(app);
            app.exit(0);
        }
        _ => {}
    }
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = build_context_menu(app)?;
    let icon = Image::from_bytes(include_bytes!("../icons/icon.png"))?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("PulseBar — Giám sát CPU / RAM / GPU")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_menu_action(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                crate::toggle_flyout_impl(tray.app_handle(), None);
            }
        })
        .build(app)?;

    Ok(())
}
