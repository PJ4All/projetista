// SPDX-License-Identifier: GPL-3.0-or-later
//! Projetista: everyday tools for network designers.
//!
//! The library holds every tool. The `projetista` command line and the desktop
//! app (`app/`) are thin front ends over it.

mod api;
pub mod bdgd;
pub mod cad;
pub mod cities;
pub mod company;
mod curves;
pub mod dwg;
pub mod dxf_out;
pub mod geo;
pub mod georef;
pub mod homes;
pub mod kml;
pub mod kmz;
pub mod locate;
pub mod mapper;
pub mod ops;
pub mod osm;
pub mod pole_kmz;
pub mod pole_project;
pub mod poles;
pub mod pptx;
pub mod route_cost;
pub mod route_project;
mod server;
pub mod sheet;
pub mod span;
pub mod streets;
pub mod ui;
pub mod xlsx;
