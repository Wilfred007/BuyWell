#![allow(deprecated)]
use anyhow::Result;
use qdrant_client::{
    prelude::*,
    qdrant::{
        vectors_config::Config, CreateCollection, Distance, PointId, PointStruct, PointsIdsList,
        PointsSelector, SearchPoints, Value as QdrantValue, VectorParams, VectorsConfig,
    },
};
use std::collections::HashMap;
use uuid::Uuid;

pub struct QdrantService {
    client: QdrantClient,
    collection_name: String,
}

impl std::fmt::Debug for QdrantService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QdrantService")
            .field("collection_name", &self.collection_name)
            .finish_non_exhaustive()
    }
}

impl QdrantService {
    pub async fn new(url: &str, collection_name: String) -> Result<Self> {
        let client = QdrantClient::from_url(url).build()?;

        let service = Self {
            client,
            collection_name,
        };

        // Initialize collection if it doesn't exist
        service.init_collection().await?;

        Ok(service)
    }

    pub async fn new_with_api_key(
        url: &str,
        api_key: &str,
        collection_name: String,
    ) -> Result<Self> {
        let client = QdrantClient::from_url(url).with_api_key(api_key).build()?;

        let service = Self {
            client,
            collection_name,
        };

        // Initialize collection if it doesn't exist
        service.init_collection().await?;

        Ok(service)
    }

    async fn init_collection(&self) -> Result<()> {
        // Try to check if collection exists, but don't fail if we can't connect
        match self.client.list_collections().await {
            Ok(collections) => {
                let collection_exists = collections
                    .collections
                    .iter()
                    .any(|c| c.name == self.collection_name);

                if !collection_exists {
                    // Try to create collection with 512 dimensions for CLIP embeddings
                    match self
                        .client
                        .create_collection(&CreateCollection {
                            collection_name: self.collection_name.clone(),
                            vectors_config: Some(VectorsConfig {
                                config: Some(Config::Params(VectorParams {
                                    size: 512, // CLIP embedding dimension
                                    distance: Distance::Cosine as i32,
                                    ..Default::default()
                                })),
                            }),
                            ..Default::default()
                        })
                        .await
                    {
                        Ok(_) => log::info!("Created Qdrant collection: {}", self.collection_name),
                        Err(e) => log::warn!(
                            "Failed to create Qdrant collection {}: {}",
                            self.collection_name,
                            e
                        ),
                    }
                } else {
                    log::info!("Qdrant collection {} already exists", self.collection_name);
                }
            }
            Err(e) => {
                log::warn!("Could not connect to Qdrant to check collections: {}", e);
                // Don't fail initialization - the service can still be used for other operations
            }
        }

        Ok(())
    }

    pub async fn upsert_embedding(
        &self,
        id: String,
        embedding: Vec<f32>,
        metadata: HashMap<String, serde_json::Value>,
    ) -> Result<()> {
        let mut payload = HashMap::new();
        for (key, value) in metadata {
            payload.insert(key, QdrantValue::from(value));
        }

        let point = PointStruct::new(id, embedding, payload);

        let _ = self
            .client
            .upsert_points(&self.collection_name, None, vec![point], None)
            .await?;

        Ok(())
    }

    pub async fn get_embedding(&self, product_image_id: Uuid) -> Result<Option<Vec<f32>>> {
        let points = self
            .client
            .get_points(
                &self.collection_name,
                None,
                &[product_image_id.to_string().into()],
                Some(true),
                Some(true),
                None,
            )
            .await?;

        if let Some(point) = points.result.first() {
            if let Some(vectors) = &point.vectors {
                if let Some(vector_options) = &vectors.vectors_options {
                    match vector_options {
                        qdrant_client::qdrant::vectors_output::VectorsOptions::Vector(v) => {
                            return Ok(Some(v.data.clone()));
                        }
                        _ => {}
                    }
                }
            }
        }

        Ok(None)
    }

    pub async fn search_similar(
        &self,
        query_vector: Vec<f32>,
        limit: u64,
        score_threshold: Option<f32>,
    ) -> Result<Vec<(Uuid, f32)>> {
        let search_points = SearchPoints {
            collection_name: self.collection_name.clone(),
            vector: query_vector,
            limit,
            score_threshold,
            with_payload: Some(true.into()),
            ..Default::default()
        };

        let search_result = self.client.search_points(&search_points).await?;

        let mut results = Vec::new();
        for scored_point in search_result.result {
            let payload = &scored_point.payload;
            if let Some(QdrantValue {
                kind: Some(qdrant_client::qdrant::value::Kind::StringValue(id_str)),
            }) = payload.get("product_image_id")
            {
                if let Ok(product_image_id) = Uuid::parse_str(&id_str) {
                    results.push((product_image_id, scored_point.score));
                }
            }
        }

        Ok(results)
    }

    pub async fn delete_embedding(&self, product_image_id: Uuid) -> Result<()> {
        let points_selector = PointsSelector {
            points_selector_one_of: Some(
                qdrant_client::qdrant::points_selector::PointsSelectorOneOf::Points(
                    PointsIdsList {
                        ids: vec![PointId {
                            point_id_options: Some(
                                qdrant_client::qdrant::point_id::PointIdOptions::Uuid(
                                    product_image_id.to_string(),
                                ),
                            ),
                        }],
                    },
                ),
            ),
        };

        let _ = self
            .client
            .delete_points(&self.collection_name, None, &points_selector, None)
            .await?;

        Ok(())
    }

    pub async fn batch_upsert_embeddings(&self, embeddings: Vec<(Uuid, Vec<f32>)>) -> Result<()> {
        let points: Vec<PointStruct> = embeddings
            .into_iter()
            .map(|(id, embedding)| {
                let mut payload = HashMap::new();
                payload.insert(
                    "product_image_id".to_string(),
                    QdrantValue::from(id.to_string()),
                );
                PointStruct::new(id.to_string(), embedding, payload)
            })
            .collect();

        let _ = self
            .client
            .upsert_points(&self.collection_name, None, points, None)
            .await?;

        Ok(())
    }
}
