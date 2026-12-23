use crate::errors::AppError;
use crate::models::response::ApiResponse;
#[cfg(feature = "clip")]
use crate::services::ClipService;
use crate::services::ProductService;
use crate::services::{GeminiService, TypesenseService};
use actix_multipart::Multipart;
use actix_web::{web, HttpResponse};
use futures_util::TryStreamExt;
use serde::Deserialize;
use sqlx::PgPool;
use std::sync::Arc;

#[derive(Deserialize)]
pub struct ImageSearchParams {
    pub limit: Option<usize>,
    pub store_id: Option<String>,
    // Add location parameters for image search
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub radius_km: Option<f64>,
}

#[derive(Deserialize)]
pub struct SearchQueryParams {
    pub category_id: Option<i32>,
    pub keyword: Option<String>,
    pub natural_query: Option<String>, // Natural language query parameter
    pub page: Option<i64>,
    pub limit: Option<i64>,
    // Add geosearch parameters
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub radius_km: Option<f64>,
    pub store_id: Option<String>,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
}

/// Search products by category with optional keyword filter or natural language query
///
/// This is a public endpoint that allows users to search products by category
/// across all stores, optionally filtering by a search keyword or using natural language.
pub async fn search_products(
    query: web::Query<SearchQueryParams>,
    db: web::Data<PgPool>,
    gemini_service: web::Data<GeminiService>,
    typesense_service: web::Data<Arc<TypesenseService>>,
) -> Result<HttpResponse, AppError> {
    let page = query.page.unwrap_or(1);
    let mut limit = query.limit.unwrap_or(10);

    if limit < 1 {
        limit = 1;
    } else if limit > 50 {
        limit = 50;
    }

    let page = if page < 1 { 1 } else { page };

    // Check if natural language query is provided
    if let Some(natural_query) = &query.natural_query {
        if !natural_query.trim().is_empty() {
            // Use natural language search with Gemini + Typesense
            let typesense_query = gemini_service
                .translate_natural_query_to_typesense(natural_query)
                .await?;

            // Build additional filters from query parameters
            let mut filters = Vec::new();

            if let Some(category_id) = query.category_id {
                if category_id > 0 {
                    filters.push(format!("category_id:{}", category_id));
                }
            }

            if let Some(store_id) = &query.store_id {
                filters.push(format!("store_id:{}", store_id));
            }

            if let Some(min_price) = query.min_price {
                filters.push(format!("price:>={}", min_price));
            }

            if let Some(max_price) = query.max_price {
                filters.push(format!("price:<={}", max_price));
            }

            // Add geosearch filter if location parameters are provided
            if let (Some(lat), Some(lng), Some(radius)) = (query.lat, query.lng, query.radius_km) {
                filters.push(format!("store_location:({}, {}) < {} km", lat, lng, radius));
            }

            // Combine Gemini filters with additional filters
            let combined_filter =
                if !typesense_query.filter_by.trim().is_empty() && !filters.is_empty() {
                    format!("{} && {}", typesense_query.filter_by, filters.join(" && "))
                } else if !typesense_query.filter_by.trim().is_empty() {
                    typesense_query.filter_by
                } else if !filters.is_empty() {
                    filters.join(" && ")
                } else {
                    String::new()
                };

            let search_result = typesense_service
                .natural_language_search_products(
                    &typesense_query.q,
                    limit as usize,
                    if combined_filter.is_empty() {
                        None
                    } else {
                        Some(combined_filter)
                    },
                    if typesense_query.sort_by.trim().is_empty() {
                        None
                    } else {
                        Some(typesense_query.sort_by)
                    },
                )
                .await?;

            let response = ApiResponse::success(
                search_result,
                "Products retrieved successfully using natural language search",
            );
            return Ok(HttpResponse::Ok().json(response));
        }
    }

    // Fallback to traditional search if no natural language query
    let category_id = query.category_id.unwrap_or(0);

    // Perform the product search
    let result = ProductService::search_products_by_category(
        &db,
        category_id,
        page,
        limit,
        query.keyword.clone(),
    )
    .await?;

    let response = ApiResponse::success(result, "Products retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

/// Search products by uploading an image
#[cfg(feature = "clip")]
pub async fn search_by_image(
    mut payload: Multipart,
    query: web::Query<ImageSearchParams>,
    clip_service: web::Data<Option<ClipService>>,
    typesense_service: web::Data<Arc<TypesenseService>>,
) -> Result<HttpResponse, AppError> {
    let limit = query.limit.unwrap_or(20).min(50);

    // Extract image from multipart form
    let mut image_data = Vec::new();
    while let Some(mut field) = payload
        .try_next()
        .await
        .map_err(|e| AppError::ValidationError(format!("Failed to read multipart data: {}", e)))?
    {
        while let Some(chunk) = field
            .try_next()
            .await
            .map_err(|e| AppError::ValidationError(format!("Failed to read image chunk: {}", e)))?
        {
            image_data.extend_from_slice(&chunk);
        }
    }

    if image_data.is_empty() {
        return Err(AppError::ValidationError(
            "No image data provided".to_string(),
        ));
    }

    // Generate embedding from uploaded image, guard if CLIP is disabled
    let clip = clip_service
        .get_ref()
        .as_ref()
        .ok_or_else(|| AppError::ConfigurationError("CLIP embedding is disabled".to_string()))?;
    let embedding = clip.generate_image_embedding_from_bytes(image_data).await?;

    // Check if this is a geosearch request
    if let (Some(lat), Some(lng)) = (query.lat, query.lng) {
        // Perform geo-aware image search
        let radius = query.radius_km.unwrap_or(10.0);

        // Build filter combining store and location
        let mut filters = Vec::new();

        if let Some(store_id) = &query.store_id {
            filters.push(format!("store_id:={}", store_id));
        }

        let filter_by = if filters.is_empty() {
            None
        } else {
            Some(filters.join(" && "))
        };

        // Use geosearch with vector similarity
        let sort_by_geo = format!("store_location({}, {}):asc", lat, lng);
        let search_results = typesense_service
            .search_products_with_filters(
                "*", // Use wildcard for image search
                if let Some(filter) = filter_by {
                    vec![filter]
                } else {
                    vec![]
                },
                &sort_by_geo,
                limit,
            )
            .await?;

        let response = ApiResponse::success(
            search_results,
            "Geo-aware image search completed successfully",
        );
        Ok(HttpResponse::Ok().json(response))
    } else {
        // Regular image search
        let filter_by = query
            .store_id
            .as_ref()
            .map(|store_id| format!("store_id:={}", store_id));

        // Use natural language search since vector search isn't implemented
        let search_results = typesense_service
            .natural_language_search_products(
                "*", // Use wildcard for image search
                limit, filter_by, None,
            )
            .await?;

        let response = ApiResponse::success(search_results, "Image search completed successfully");
        Ok(HttpResponse::Ok().json(response))
    }
}

/// Search products by uploading an image (CLIP disabled at compile time)
#[cfg(not(feature = "clip"))]
pub async fn search_by_image(mut payload: Multipart) -> Result<HttpResponse, AppError> {
    // Extract image from multipart form -- a caller with no image still gets a
    // real validation error before the "CLIP disabled" error, matching the
    // ordering of the clip-enabled handler above.
    let mut image_data = Vec::new();
    while let Some(mut field) = payload
        .try_next()
        .await
        .map_err(|e| AppError::ValidationError(format!("Failed to read multipart data: {}", e)))?
    {
        while let Some(chunk) = field
            .try_next()
            .await
            .map_err(|e| AppError::ValidationError(format!("Failed to read image chunk: {}", e)))?
        {
            image_data.extend_from_slice(&chunk);
        }
    }

    if image_data.is_empty() {
        return Err(AppError::ValidationError(
            "No image data provided".to_string(),
        ));
    }

    Err(AppError::ConfigurationError(
        "CLIP embedding is disabled".to_string(),
    ))
}

/// Search products by text query (enhanced with CLIP)
#[cfg(feature = "clip")]
pub async fn search_by_text(
    query: web::Query<SearchQueryParams>,
    clip_service: web::Data<Option<ClipService>>,
    typesense_service: web::Data<Arc<TypesenseService>>,
    pool: web::Data<PgPool>,
    gemini_service: web::Data<GeminiService>,
) -> Result<HttpResponse, AppError> {
    let limit = query.limit.unwrap_or(20).min(50) as usize;

    // Check if this is a geosearch request
    let is_geosearch = query.lat.is_some() && query.lng.is_some();

    if is_geosearch {
        // Perform geosearch with optional text query
        let lat = query.lat.unwrap();
        let lng = query.lng.unwrap();
        let radius = query.radius_km.unwrap_or(10.0);

        // Build filter conditions
        let mut filters = Vec::new();

        if let Some(category_id) = query.category_id {
            if category_id > 0 {
                filters.push(format!("category_id:={}", category_id));
            }
        }

        if let Some(store_id) = &query.store_id {
            filters.push(format!("store_id:={}", store_id));
        }

        if let Some(min_price) = query.min_price {
            if let Some(max_price) = query.max_price {
                filters.push(format!("price:[{}..{}]", min_price, max_price));
            } else {
                filters.push(format!("price:>={}", min_price));
            }
        } else if let Some(max_price) = query.max_price {
            filters.push(format!("price:<={}", max_price));
        }

        let filter_by = if filters.is_empty() {
            None
        } else {
            Some(filters.join(" && "))
        };

        // Perform geosearch using search_products_with_filters
        let sort_by_geo = format!("store_location({}, {}):asc", lat, lng);
        let search_results = typesense_service
            .search_products_with_filters(
                query.keyword.as_deref().unwrap_or("*"),
                if let Some(filter) = filter_by {
                    vec![filter]
                } else {
                    vec![]
                },
                &sort_by_geo,
                limit,
            )
            .await?;

        let response = ApiResponse::success(search_results, "Geosearch completed successfully");
        Ok(HttpResponse::Ok().json(response))
    } else if let Some(keyword) = &query.keyword {
        // Enhanced text search with CLIP embeddings if available
        let text_embedding = if let Some(clip) = clip_service.get_ref().as_ref() {
            Some(clip.generate_text_embedding(keyword).await?)
        } else {
            None
        };

        // Build filter for category if specified
        let mut filters = Vec::new();

        if let Some(category_id) = query.category_id {
            if category_id > 0 {
                filters.push(format!("category_id:={}", category_id));
            }
        }

        if let Some(store_id) = &query.store_id {
            filters.push(format!("store_id:={}", store_id));
        }

        if let Some(min_price) = query.min_price {
            if let Some(max_price) = query.max_price {
                filters.push(format!("price:[{}..{}]", min_price, max_price));
            } else {
                filters.push(format!("price:>={}", min_price));
            }
        } else if let Some(max_price) = query.max_price {
            filters.push(format!("price:<={}", max_price));
        }

        let filter_by = if filters.is_empty() {
            None
        } else {
            Some(filters.join(" && "))
        };

        // If CLIP is available, perform both text and vector search; else text-only
        let text_results = typesense_service
            .natural_language_search_products(
                keyword,
                if text_embedding.is_some() {
                    limit / 2
                } else {
                    limit
                },
                filter_by.clone(),
                None,
            )
            .await?;

        let combined_results = if let Some(_embedding) = text_embedding {
            // For now, just use text search results since vector search isn't implemented
            let vector_results = typesense_service
                .natural_language_search_products(keyword, limit / 2, filter_by, None)
                .await?;
            // Combine and deduplicate results
            combine_search_results(vector_results, text_results)
        } else {
            text_results
        };

        let response =
            ApiResponse::success(combined_results, "Enhanced search completed successfully");
        Ok(HttpResponse::Ok().json(response))
    } else {
        // Fallback to existing category search
        search_products(query, pool, gemini_service, typesense_service).await
    }
}

/// Search products by text query (CLIP disabled at compile time -- text-only,
/// same behavior `ClipConfig::install_enabled = false` already produces today).
#[cfg(not(feature = "clip"))]
pub async fn search_by_text(
    query: web::Query<SearchQueryParams>,
    typesense_service: web::Data<Arc<TypesenseService>>,
    pool: web::Data<PgPool>,
    gemini_service: web::Data<GeminiService>,
) -> Result<HttpResponse, AppError> {
    let limit = query.limit.unwrap_or(20).min(50) as usize;

    // Check if this is a geosearch request
    let is_geosearch = query.lat.is_some() && query.lng.is_some();

    if is_geosearch {
        // Perform geosearch with optional text query
        let lat = query.lat.unwrap();
        let lng = query.lng.unwrap();
        let radius = query.radius_km.unwrap_or(10.0);

        // Build filter conditions
        let mut filters = Vec::new();

        if let Some(category_id) = query.category_id {
            if category_id > 0 {
                filters.push(format!("category_id:={}", category_id));
            }
        }

        if let Some(store_id) = &query.store_id {
            filters.push(format!("store_id:={}", store_id));
        }

        if let Some(min_price) = query.min_price {
            if let Some(max_price) = query.max_price {
                filters.push(format!("price:[{}..{}]", min_price, max_price));
            } else {
                filters.push(format!("price:>={}", min_price));
            }
        } else if let Some(max_price) = query.max_price {
            filters.push(format!("price:<={}", max_price));
        }

        let filter_by = if filters.is_empty() {
            None
        } else {
            Some(filters.join(" && "))
        };

        // Perform geosearch using search_products_with_filters
        let sort_by_geo = format!("store_location({}, {}):asc", lat, lng);
        let search_results = typesense_service
            .search_products_with_filters(
                query.keyword.as_deref().unwrap_or("*"),
                if let Some(filter) = filter_by {
                    vec![filter]
                } else {
                    vec![]
                },
                &sort_by_geo,
                limit,
            )
            .await?;

        let response = ApiResponse::success(search_results, "Geosearch completed successfully");
        Ok(HttpResponse::Ok().json(response))
    } else if let Some(keyword) = &query.keyword {
        // CLIP not compiled in -- text-only search, matching the
        // `clip_service.get_ref().as_ref()` == None path of the clip-enabled handler.
        let text_embedding: Option<Vec<f32>> = None;

        // Build filter for category if specified
        let mut filters = Vec::new();

        if let Some(category_id) = query.category_id {
            if category_id > 0 {
                filters.push(format!("category_id:={}", category_id));
            }
        }

        if let Some(store_id) = &query.store_id {
            filters.push(format!("store_id:={}", store_id));
        }

        if let Some(min_price) = query.min_price {
            if let Some(max_price) = query.max_price {
                filters.push(format!("price:[{}..{}]", min_price, max_price));
            } else {
                filters.push(format!("price:>={}", min_price));
            }
        } else if let Some(max_price) = query.max_price {
            filters.push(format!("price:<={}", max_price));
        }

        let filter_by = if filters.is_empty() {
            None
        } else {
            Some(filters.join(" && "))
        };

        let text_results = typesense_service
            .natural_language_search_products(
                keyword,
                if text_embedding.is_some() {
                    limit / 2
                } else {
                    limit
                },
                filter_by,
                None,
            )
            .await?;

        let response = ApiResponse::success(text_results, "Enhanced search completed successfully");
        Ok(HttpResponse::Ok().json(response))
    } else {
        // Fallback to existing category search
        search_products(query, pool, gemini_service, typesense_service).await
    }
}

#[cfg(feature = "clip")]
fn combine_search_results(
    vector_results: serde_json::Value,
    text_results: serde_json::Value,
) -> serde_json::Value {
    let mut combined_hits = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    // Add text search results first (higher priority for keyword searches)
    if let Some(text_hits) = text_results.get("hits").and_then(|h| h.as_array()) {
        for hit in text_hits {
            if let Some(doc_id) = hit
                .get("document")
                .and_then(|d| d.get("id"))
                .and_then(|id| id.as_str())
            {
                if seen_ids.insert(doc_id.to_string()) {
                    combined_hits.push(hit.clone());
                }
            }
        }
    }

    // Add vector search results (avoiding duplicates)
    if let Some(vector_hits) = vector_results.get("hits").and_then(|h| h.as_array()) {
        for hit in vector_hits {
            if let Some(doc_id) = hit
                .get("document")
                .and_then(|d| d.get("id"))
                .and_then(|id| id.as_str())
            {
                if seen_ids.insert(doc_id.to_string()) {
                    combined_hits.push(hit.clone());
                }
            }
        }
    }

    // Create combined response using text_results as template
    let mut combined_response = text_results.clone();
    combined_response["hits"] = serde_json::Value::Array(combined_hits.clone());
    combined_response["found"] =
        serde_json::Value::Number(serde_json::Number::from(combined_hits.len()));

    combined_response
}
